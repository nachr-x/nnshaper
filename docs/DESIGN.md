# nnShaper 技术架构与设计方案

> **nnShaper**（Native Network Shaper）是一款面向 macOS 的开源菜单栏网络监控与按应用内核级限速工具。本文档记录了当前 v0.1 实现方案的详细架构，并对比总结了项目立项阶段评估过的其他技术路线。

---

## 1. 项目目标与设计约束

### 1.1 核心功能目标
1. **菜单栏实时网速指示器**：在 macOS 菜单栏以紧凑的双行等宽数字实时展示全局上传/下载速率（`↑ ...` / `↓ ...`）。
2. **按应用维度实时监控与管控**：
   - 将多进程架构应用（如 Chrome、Electron 的 Helper / Renderer / XPC 子进程）归并至所属应用本身，统计实时吞吐与会话累计流量。
   - 支持按应用独立设置下载限速、上传限速及一键断网（`Block Network`）。

### 1.2 硬性工程约束
- **无需付费 Apple 开发者账号（$99/年）**：源码与构建产物可直接在本地编译运行，不依赖 Apple 签发的特殊 Entitlements。
- **保持 SIP（System Integrity Protection）开启**：不要求用户关闭系统完整性保护，也不依赖已废弃的内核扩展（`kext`）。
- **与现有 VPN / 代理软件无感共存**：用户可能同时运行 Clash / Surge TUN 模式、Tailscale、公司 VPN 或局域网透明网关代理，工具不得劫持系统默认路由或破坏现有代理链路。
- **纯开源可复现构建**：仅需安装 Xcode Command Line Tools（`swift`、`clang`）与 Rust 工具链（`cargo`）即可从源码构建完整的 `.app` 安装包，无需完整版 `Xcode.app`。

---

## 2. 总体架构与模块划分

### 2.1 架构拓扑

nnShaper 采用**用户态菜单栏 UI + 特权后台守护进程**的经典 C/S 分离架构，通过 Unix Domain Socket 通信，由守护进程直接驱动 macOS 原生 `pf` + `dummynet` 内核流量整形器：

```mermaid
flowchart TB
    subgraph userSpace["用户态（普通权限）"]
        app["nnShaper.app (SwiftUI + AppKit, LSUIElement)"]
        localMon["LocalMonitor.swift (Monitor-Only 无特权降级采集)"]
        client["DaemonClient.swift (Unix Socket NDJSON 客户端)"]
        app --> client
        app -.->|"Daemon 未安装时降级"| localMon
    end

    sock["/var/run/nnshaper.sock (Unix Domain Socket, root:staff 0660)"]
    client <-->|"NDJSON RPC (1s 轮询 / 控制指令)"| sock

    subgraph daemonSpace["特权后台服务 (LaunchDaemon: dev.nachr.nnshaperd, root)"]
        server["server.rs (并发连接处理)"]
        monitor["monitor.rs (全局网卡采样 + nettop 增量解析 + 60s 环形历史)"]
        process["process.rs (外层 .app Bundle 归并)"]
        ffi["ffi.rs + darwin_net.c (Darwin SDK C Shim)"]
        shaper["shaper.rs (PF 子锚点 + dnctl 管道管理)"]

        sock <--> server
        server --> monitor
        server --> shaper
        monitor --> process
        process --> ffi
        shaper --> ffi
    end

    subgraph kernelSpace["macOS 内核与系统组件"]
        ifaddrs["getifaddrs (物理网卡字节计数)"]
        nettop["/usr/bin/nettop (按 PID 网络增量统计)"]
        libproc["libproc (proc_listallpids / proc_pidfdinfo)"]
        pf["pfctl -a com.apple/nnshaper (包过滤与 dummynet 规则)"]
        dnctl["dnctl pipe (内核带宽整形队列)"]

        ffi --> ifaddrs
        ffi --> libproc
        monitor --> nettop
        shaper --> pf
        shaper --> dnctl
    end
```

### 2.2 双运行模式设计
- **Monitor Only（零特权只读模式）**：
  - 用户直接打开 `nnShaper.app` 即可工作，无需任何授权或后台服务。
  - 当 `/var/run/nnshaper.sock` 不可用时，`AppStore` 自动切换至 `LocalMonitor.swift` 采样全局网卡与 `nettop` 进程速率；此时面板仅展示速率监控，并在触发限速/断网操作时引导用户在 Settings 中一键安装守护进程。
- **Kernel Shaper（内核整形模式）**：
  - 通过 UI 内置按钮或 `make install-daemon` 执行 `scripts/install-daemon.sh`，将 `nnshaperd` 安装至 `/usr/local/bin/nnshaperd` 并注册为系统级 `LaunchDaemon`（`/Library/LaunchDaemons/dev.nachr.nnshaperd.plist`）。
  - 守护进程以 `root` 身份常驻，具备操作 `pf` / `dnctl` 与查询全系统所有进程 socket FD 的权限。

### 2.3 代码目录与职责清单

| 路径 | 角色 / 模块职责 |
| --- | --- |
| [daemon/src/main.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/main.rs) | 守护进程入口、CLI 参数（`--socket`、`--no-pf`）、信号处理（`SIGINT`/`SIGTERM`）、线程调度与优雅退出 |
| [daemon/src/darwin_net.c](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/darwin_net.c) | C Shim：封装 `<libproc.h>`、`<sys/proc_info.h>`、`<ifaddrs.h>`，提供 PID 枚举、路径解析、活跃 TCP/UDP 端口提取、物理网卡字节统计及权限 helper |
| [daemon/src/ffi.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/ffi.rs) | Rust 安全 FFI 包装层（构建脚本 [daemon/build.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/build.rs) 通过 `clang` 静态编译 `darwin_net.c`） |
| [daemon/src/process.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/process.rs) | `resolve_app_identity` 外层 `.app` 包路径归并，以及全系统运行中 PID 快照扫描 |
| [daemon/src/monitor.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/monitor.rs) | 全局物理网卡 1 秒采样（60 秒 `VecDeque<SpeedPoint>` 历史）、`nettop` 进程流量增量采集、活跃端口/规则聚合快照生成 |
| [daemon/src/shaper.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/shaper.rs) | `ShaperEngine`：按规则解析活跃端口、分配双向 `dnctl` 管道、按变更渲染并热加载 `com.apple/nnshaper` PF 规则 |
| [daemon/src/protocol.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/protocol.rs) | Unix Socket NDJSON 请求/响应及快照数据结构定义 |
| [daemon/src/server.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/server.rs) | 非阻塞 `UnixListener` 接收端、每连接独立线程调度与 JSON-RPC 分发 |
| [app/Sources/nnShaper/](file:///Users/nachr-dev/pj/nnMonitor/app/Sources/nnShaper) | 原生 SwiftUI + AppKit 菜单栏客户端（`NSStatusItem`、`NSPopover`、Settings `NSWindow`、`AppStore`、`DaemonClient`、`LocalMonitor`） |
| [scripts/](file:///Users/nachr-dev/pj/nnMonitor/scripts) | `bundle-app.sh`（`.app` 打包与签名）、`package-dmg.sh`（`arm64` DMG 打包）、`make-icns.sh`（图标转换）、`install-daemon.sh` / `uninstall-daemon.sh`（详见 [BUILD.md](BUILD.md)） |
| [assets/](file:///Users/nachr-dev/pj/nnMonitor/assets) | 已合成的 1024×1024 HIG 圆角矩形图标 `AppIcon.png` 与全尺寸 `AppIcon.icns` |

---

## 3. 当前实现方案详解

### 3.1 Rust 守护进程并发模型与生命周期
[daemon/src/main.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/main.rs) 启动后围绕共享状态 `Arc<Mutex<MonitorState>>` 与 `Arc<Mutex<ShaperEngine>>` 运行 4 个核心工作单元：
1. **网卡采样与 PID 扫描线程（`spawn_interface_sampler`）**：
   - 每 **1 秒** 调用 `ffi::global_if_bytes()` 计算物理网卡总收发字节差值，更新 `global_rx_bps` / `global_tx_bps`、会话累计流量，并写入固定长度为 **60** 的 `VecDeque<SpeedPoint>` 环形历史缓冲。
   - 每 **2 秒**（`tick_count % 2 == 0`）执行一次 `snapshot_running_app_pids()` 全系统 PID 扫描，确保在某应用尚未产生新流量但刚派生子进程（如浏览器新开渲染进程）时，限速/断网规则仍能提前捕获其新端口。
2. **`nettop` 流量采集线程（`spawn_nettop_collector`）**：
   - 通过 `openpty` 为 `/usr/bin/nettop -P -L 0 -s 1 -n -d -J bytes_in,bytes_out` 分配伪终端（PTY，关闭 `ECHO`/`ONLCR`），促使 Darwin libc 使用行缓冲（`_IOLBF`）每秒实时刷出样本，避免标准管道全缓冲（`_IOFBF`）导致进程速率卡顿约 20+ 秒才批量吐出。
   - 配合 `poll` 50ms 空闲刷新机制（行输出结束后 50ms 立即提交当前样本，无需等待下一秒首行触发），将单次采样到入库延迟控制在 ~50ms。
   - **首帧丢弃机制**：`nettop -d` 第 1 个采样块（`header_count == 1`）返回的是自系统启动以来的累计字节数，并非 1 秒增量；`monitor.rs` 显式丢弃该样本，仅从 `header_count >= 2` 起累加进瞬时速率与会话总量。
   - 异常退出后自动休眠 2 秒重启；守护进程退出时通过记录在 `AtomicI32` 中的子进程 PID 向 `nettop` 发送 `SIGTERM`，避免 `join()` 阻塞。
3. **规则同步循环（250ms Tick）**：
   - 主线程每 **250 毫秒** 收集受控应用的 PID 列表并调用 `ShaperEngine::sync(&pids)`；当客户端通过 `set_rule` / `set_enabled` / `reset_all` 下发变更时也会在请求线程中立即触发一次同步，降低操作生效延迟。
4. **Unix Socket 服务端（`server.rs`）**：
   - `UnixListener` 设非阻塞轮询 `running` 标志，但 `accept()` 成功后立即将客户端 `UnixStream` 显式切回阻塞模式（`stream.set_nonblocking(false)`），避免 macOS 上子 Socket 继承 `O_NONBLOCK` 导致 `read_line` 误报 `WouldBlock` 断连；单次读写超时 5 秒。
   - 以 `root` 运行时，通过 `nn_chown_staff` 将 `/var/run/nnshaper.sock` 属组设为 `staff`（GID `20`）并设权限为 `0o660`，使普通桌面登录用户下的 `nnShaper.app` 无需提权即可连接通信。
   - 收到 `SIGINT` / `SIGTERM` 或 `ShaperEngine` 被 `Drop` 时，执行 `shutdown()`：清空 `com.apple/nnshaper` 锚点、删除已创建的 `dnctl` 管道、调用 `pfctl -X <token>` 归还 PF 引用计数，并清理 socket 文件，确保系统网络状态零残留。

### 3.2 Darwin C Shim 与多进程归并
- **系统状态读取（[daemon/src/darwin_net.c](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/darwin_net.c)）**：
  - **进程与路径枚举**：使用标准 `<libproc.h>` API `proc_listallpids` 和 `proc_pidpath`，不依赖私有内核符号。
  - **活跃端口提取（`nn_pid_inet_ports`）**：调用 `proc_pidinfo(..., PROC_PIDLISTFDS, ...)` 遍历进程文件描述符，筛选 `PROX_FDTYPE_SOCKET` 后通过 `proc_pidfdinfo(..., PROC_PIDFDSOCKETINFO, ...)` 提取 IPv4/IPv6 的本地端口（`insi_lport`）和协议类型（TCP `6` / UDP `17`）。对于 TCP 显式过滤 `TSI_S_LISTEN` 与 `TSI_S_CLOSED` 状态并忽略 `lport == 0`，避免误把监听端口或未绑定 socket 纳入整形规则。
  - **全局物理网卡筛选（`nn_global_if_bytes`）**：基于 `getifaddrs` 遍历 `AF_LINK` 接口，仅保留 `IFF_UP | IFF_RUNNING` 且非 `IFF_LOOPBACK` 接口，并过滤掉 `lo`、`awdl`、`llw`、`anpi`、`anri`、`bridge`、`gif`、`stf`、`utun`、`ap`、`nan`、`XHC` 等虚拟或隧道前缀，防止主网卡统计与代理 `utun` 发生流量重复计算。
- **外层 `.app` 归并（[daemon/src/process.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/process.rs)）**：
  - `resolve_app_identity` 从可执行文件路径根部逐级遍历路径组件，命中**第一个**以 `.app` 结尾的目录即作为 `app_id`（例如将 `/Applications/Google Chrome.app/Contents/Frameworks/.../Helpers/Google Chrome Helper (Renderer).app/...` 归并至 `/Applications/Google Chrome.app`）。
  - 对于无 `.app` 包壳的命令行工具（如 `/usr/bin/curl`），归一为 `bin:<executable_name>`；若短命进程在路径解析前已退出，则回退使用 `nettop` 输出的进程名。

### 3.3 内核级流量整形与断网引擎（`pf` + `dummynet`）
macOS 默认的 `/etc/pf.conf` 原生预留了以下两个系统级子锚点挂载点：
- `dummynet-anchor "com.apple/*"`
- `anchor "com.apple/*"`

[daemon/src/shaper.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/shaper.rs) 利用这一系统特性，在不修改 `/etc/pf.conf`、也**绝不执行 `pfctl -F all` 清空主规则表**的前提下，通过子锚点 `com.apple/nnshaper` 独立托管全部规则：

1. **引用计数式 PF 开关**：
   - 首次加载规则时执行 `/sbin/pfctl -E`，从输出中解析系统分配的引用计数 Token；关闭时仅以 `pfctl -X <token>` 释放自身引用，不会影响 macOS 自带防火墙或第三方工具的 PF 状态。
2. **Pipe 分配与无感知动态调速**：
   - 管道编号从 `PIPE_BASE = 200` 起步，每个限速应用分配一对连续管道：下载管道 `base`、上传管道 `base + 1`。
   - 速率转换 `bps_to_kbit` 将字节速率转为 `Kbit/s`（最低兜底 `8 Kbit/s`）。
   - 仅当目标速率与 `active_pipe_kbits` 缓存不一致时，才调用 `dnctl pipe <id> config bw <kbit>Kbit/s`；**调整限速带宽无需重载 PF 规则，也不会中断现有 TCP 长连接**。
3. **基于本地源端口的精准规则与 Diff 热加载**：
   - 对受控应用提取其当前所有活跃本地 TCP/UDP 端口集合，生成规则：
     - **下载限速**：`dummynet in quick proto <tcp|udp> from any to any port ... pipe <dl_pipe>`
     - **上传限速**：`dummynet out quick proto <tcp|udp> from any port ... to any pipe <ul_pipe>`
     - **完全断网**：双向生成 `block drop quick proto <tcp|udp> from any to any port ...` 与 `from any port ... to any`
   - 通过对比 `ruleset != self.last_ruleset`，仅在规则文本实际变化（如应用新建/关闭 socket、用户修改规则）时才执行 `pfctl -a com.apple/nnshaper -f -` 原子替换子锚点内容。

> **原型验证结果（macOS 27.2.1 arm64 实测）**：
> 在开发阶段使用临时 PoC 脚本下载 `noble-server-cloudimg-riscv64.img` 进行实测：未限速基线达 `15.4 MB/s`；仅针对 `curl` 本地端口（`59281`）挂载 `2 Mbit/s` 管道后，该连接速率平稳降至 `~240-243 KB/s` 且连接不断开；同一时刻访问相同远端 IP（`185.125.190.40:443`）的第二个并发 `curl`（端口 `59282`）保持 `4.3 MB/s` 全速不受影响；动态将管道提升至 `8 Mbit/s` 后立即升至 `~972 KB/s`，清空子锚点后恢复 `12.2 MB/s`。

### 3.4 IPC 通信协议
客户端与守护进程通过 `/var/run/nnshaper.sock` 交换以换行符分隔的 JSON（NDJSON），定义于 [daemon/src/protocol.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/protocol.rs)：
- **控制指令（`Request`）**：
  - `ping`：探测守护进程存活、版本及 `shaper_available` / `enabled` 状态。
  - `get_snapshot`：获取完整快照 `DaemonSnapshot`（主网卡名称、全局收发速率、会话累计字节、60 秒历史序列、以及按实时速率与规则优先级排序的最多 50 条 `AppTrafficEntry`）。
  - `set_rule`：按 `app_id` 设置/清除 `download_limit_bps`、`upload_limit_bps` 与 `blocked`（三者均为空/false 时自动移除规则）。
  - `reset_all`：清空所有限速与断网规则。
  - `set_enabled`：总开关，暂停或恢复所有已配置的整形规则。

### 3.5 菜单栏客户端与 CLT 无宏编译适配
- **UI 结构（[app/Sources/nnShaper/](file:///Users/nachr-dev/pj/nnMonitor/app/Sources/nnShaper)）**：
  - 配置 `LSUIElement = true` 作为纯菜单栏应用运行（不占 Dock 栏图标），由 `NSStatusItem` 渲染双行等宽网速文本，点击弹出 `NSPopover`（集成 `Active / Limited / Blocked` 过滤、60s 双线 Sparkline、对数刻度限速滑块、常用预设档位 `250 KB/s` / `1 MB/s` / `5 MB/s` / `∞` 及断网开关），并通过独立 `NSWindow` 提供设置页面（单位切换、开机自启 `SMAppService`、Daemon 一键安装/卸载）。
  - 守护进程的安装与卸载通过 `osascript` 调用 `do shell script ... with administrator privileges` 弹出 macOS 原生管理员密码框完成。
- **独立 Command Line Tools 编译适配**：
  - 在未安装完整版 `Xcode.app` 仅安装 Xcode Command Line Tools 的环境下，MacOSX SDK 将 SwiftUI `@State` 定义为依赖 `SwiftUIMacros` 插件的宏，直接调用 `swift build` 会报插件缺失错误。
  - 因此 `nnShaper` 将所有弹窗与行内交互状态（如 `hoveredAppId`、`draftDlSlider`、`draftUlSlider`、`expandedAppId`）统一收敛至 `@MainActor final class AppStore: ObservableObject` 的 `@Published` 属性中，彻底规避宏编译依赖，保证开源用户在仅装 CLT 的机器上即可成功构建。

### 3.6 守护进程语言选型：从 Go 转向 Rust 的考量
项目早期曾考虑使用 Go 编写守护进程，最终切为 Rust，主要基于以下几点权衡：
- **零 GC 与极低常驻开销**：守护进程常驻后台并每 250ms–1s 周期执行系统调用，Rust 无 GC 停顿且 release 产物体积仅约 `828 KB`，适合轻量级系统工具。
- **原生零开销 C FFI**：调用 Darwin `<libproc.h>` / `<ifaddrs.h>` 无需承担 `cgo` 的跨调用栈切换开销，通过 `build.rs` 直接编译 `darwin_net.c` 即可。
- **确定性资源回收**：特权守护进程直接操作内核 `pf` 锚点与引用计数 Token，借助 Rust RAII `Drop` 机制可在异常分支或退出路径确保规则清理与 `pfctl -X` 释放。

---

## 4. 备选与已放弃技术方案对比

在确定 `pf + dummynet` 方案之前，团队先后评估了以下 4 类 macOS 流量监控与管控技术路线：

| 方案 | 无需 $99 开发者账号 | 保持开启 SIP | 与 VPN/代理无感共存 | 按 App 监控精度 | 限速/断网能力 | 结论 |
| --- | --- | --- | --- | --- | --- | --- |
| **当前方案：`libproc` + `nettop` + `pf`/`dummynet`** | **是** | **是** | **是** | 高（进程/Bundle 归并） | 原生内核级 TCP/UDP 限速与丢包 | **采用** |
| Apple `NetworkExtension`（`NETransparentProxyProvider` / `NEFilterDataProvider`） | 否（需付费账号与特殊 Entitlement） | 需开发签名或关闭 SIP | 较好（系统层顺序拦截） | 极高（直接携带 audit token） | 极强（流级控制） | 放弃 |
| 内核扩展 `kext` / `DYLD_INSERT_LIBRARIES` 注入 | 是 | **否**（`kext` 废弃、注入被 SIP/Hardened Runtime 拦截） | 视实现而定 | 高 | 强 | 放弃 |
| 虚拟网卡 `utun` + 用户态协议栈（如 Go + gVisor `netstack`） | 是 | 是 | **否**（争夺默认路由 / 环回代理归因错乱） | 中（依赖外发五元组反查） | 强（用户态令牌桶） | 放弃 |
| 系统 HTTP/SOCKS5 代理链劫持 | 是 | 是 | **否**（覆盖用户系统代理） | 低（仅覆盖遵守代理环境变量的 App） | 仅限代理协议流量 | 放弃 |

### 各已放弃方案详细评估

#### 4.1 Apple 官方 `NetworkExtension`（透明代理 / 内容过滤）
- **机制**：通过 System Extension 注册 `NETransparentProxyProvider` 或 `NEFilterDataProvider`，由内核直接回调携带进程身份（`audit_token_t`）的 TCP/UDP 数据流，是闭源商业软件（如 Little Snitch、LuLu 现代版等）的标准方案。
- **放弃原因**：`NetworkExtension` 的系统扩展权限（Entitlements）严格绑定付费 Apple Developer Program 账号（$99/年）与 Apple 审批；若不具备对应签名，在开启 SIP 的 macOS 上无法加载 System Extension，违背项目“开源可自编译 + 零付费账号 + 开启 SIP”的核心约束。

#### 4.2 内核扩展（`kext`）与动态库注入（`DYLD_INSERT_LIBRARIES`）
- **机制**：早期 macOS 通过 `Socket Filter` (`kext`) 或向目标进程注入钩子拦截 `connect`/`send`/`recv` 实现限速。
- **放弃原因**：现代 macOS（尤其是 Apple Silicon）已废弃传统网络 `kext` 且加载需降低安全策略；而 `DYLD_INSERT_LIBRARIES` 会被 SIP 与应用的 Hardened Runtime 直接剥离，无法作用于系统应用及绝大多数现代商业软件。

#### 4.3 虚拟网卡 `utun` + 用户态协议栈（Go + gVisor `netstack`）
- **机制**：创建一块虚拟 `utun` 网卡接管全局默认路由，流量进入用户态协议栈后反查五元组归属进程，并在用户态做令牌桶限速后再由物理网卡发出。
- **放弃原因（最大痛点：与现有 VPN / 代理软件冲突）**：
  1. **路由表争夺**：若用户同时开启 Clash/Surge TUN、Tailscale 或公司 VPN，多块 `utun` 会相互争夺 `0.0.0.0/0` 或细分路由，极易导致断网或回环。
  2. **代理归因失真**：若用户开启的是系统 HTTP/SOCKS5 代理（如连向 `127.0.0.1:7890`），原应用先把流量发给本地代理端口，真正经 `utun` 外发时的五元组进程是代理软件自身（如 `mihomo`/`Surge`），无法区分原始应用。
  3. **“单一 TUN + 上游代理”方案破坏透明性**：曾评估过让用户关闭原代理软件的 TUN 并把 `nnShaper` 作为前置 TUN 再转发至上游代理，但该方案需要用户手动修改代理拓扑并承担额外调试/排错成本，无法做到“用户无感知”。

#### 4.4 系统 HTTP/SOCKS5 代理劫持
- **机制**：修改 `scutil` 系统代理指向本地限速代理进程，作为中间人转发请求。
- **放弃原因**：大量原生工具、游戏、下载器、QUIC/HTTP3 与自定义 UDP 协议不走系统 HTTP/SOCKS5 代理（导致漏控）；且强行改写系统代理会直接破坏用户原有的代理软件配置。

---

## 5. 当前已知限制与后续演进方向

基于当前 v0.1 实现，以下几个工程细节已明确列为后续版本优化方向：
1. **极端短连接发现延迟**：`ShaperEngine` 默认按 250ms 周期轮询新 socket 端口；对于极短命的新建并发连接，在首个 250ms 窗口内可能来不及被绑定到 `dnctl` 管道（可通过事件驱动监听或缩减活跃规则应用的扫描间隔优化）。
2. **本地回环代理（`127.0.0.1`）场景的局限**：macOS 默认 `/etc/pf.conf` 含有 `set skip on lo0`，导致访问 `127.0.0.1:<port>` 本地代理的流量默认绕过 `pf` 锚点，且在全局流经本地代理端口时 `nettop` 也会体现代理进程本身的转发吞吐。v0.2 计划针对该场景调研轻量级透明回环协同机制，在保持用户零感知的前提下补全代理后流量归因与整形。
3. **规则持久化与离线应用预设**：目前限速/断网规则保存在 `nnshaperd` 内存中（守护进程重启后清零），后续计划增加本地配置文件持久化，并提供独立 Dashboard 窗口支持查看历史报表及为未启动的应用预先配置规则。
4. **Swift 6 并发告警清理**：[AppStore.swift](file:///Users/nachr-dev/pj/nnMonitor/app/Sources/nnShaper/AppStore.swift) 在 `workerQueue.async` 闭包中访问 `@MainActor` 隔离的 `daemonClient` / `localMonitor` 存在非致命编译告警，后续可通过捕获局部变量并标记 `@unchecked Sendable`（两者内部均已使用 `NSLock` 保护）消除告警。
