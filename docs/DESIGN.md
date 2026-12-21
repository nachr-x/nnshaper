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
        cli["nnshaper (免 sudo CLI 客户端)"]
        localMon["LocalMonitor.swift (Monitor-Only 无特权降级采集)"]
        client["DaemonClient.swift (Unix Socket NDJSON 客户端)"]
        app --> client
        app -.->|"Daemon 未安装时降级"| localMon
    end

    sock["/var/run/nnshaper.sock (Unix Domain Socket, root:staff 0660)"]
    client <-->|"NDJSON RPC (1s 轮询 / 控制指令)"| sock
    cli <-->|"NDJSON RPC (控制与查询)"| sock

    subgraph daemonSpace["特权后台服务 (LaunchDaemon: dev.nachr.nnshaperd, root)"]
        server["server.rs (并发连接处理)"]
        monitor["monitor.rs (全局网卡采样 + ntstat 事件流 / nettop 降级 + 60s 环形历史)"]
        config["config.rs (state.json 规则持久化)"]
        process["process.rs (外层 .app Bundle 归并)"]
        ffi["ffi.rs + darwin_net.c (Darwin SDK C Shim)"]
        shaper["shaper.rs (事件驱动 PF 子锚点 + dnctl 管道管理)"]

        sock <--> server
        server --> monitor
        server --> shaper
        server --> config
        monitor -->|"ShaperSignal::FlowChanged"| shaper
        monitor --> process
        process --> ffi
        shaper --> ffi
    end

    subgraph kernelSpace["macOS 内核与系统组件"]
        ifmib["IFMIB_IFDATA (64 位物理网卡字节计数)"]
        ntstat["NetworkStatistics.framework (NStatManager 实时 Socket 事件与流量)"]
        nettop["/usr/bin/nettop (不可用时降级采集)"]
        libproc["libproc (proc_listallpids / proc_pidfdinfo)"]
        pf["pfctl -a com.apple/nnshaper (包过滤与 dummynet 规则)"]
        dnctl["dnctl pipe (内核带宽整形队列)"]

        ffi --> ifmib
        ffi --> ntstat
        ffi --> libproc
        monitor -.->|"ntstat 不可用时降级"| nettop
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
| [daemon/src/main.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/main.rs) | 守护进程入口、CLI 参数（`--socket`、`--state`、`--no-pf`）、信号处理（`SIGINT`/`SIGTERM`）、`ShaperSignal` 事件驱动调度与四步优雅退出 |
| [daemon/src/darwin_net.c](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/darwin_net.c) | C Shim：封装 `<libproc.h>`、`<sys/proc_info.h>`、64 位 `IFMIB_IFDATA` 与 `SCDynamicStore` 主网卡查询，以及动态 `dlopen` `NetworkStatistics.framework` + GCD 回调与 `dispatch_set_finalizer_f` 生命周期管理 |
| [daemon/src/ffi.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/ffi.rs) | Rust 安全 FFI 包装层（构建脚本 [daemon/build.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/build.rs) 通过 `clang -fblocks` 静态编译 `darwin_net.c`） |
| [daemon/src/process.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/process.rs) | `resolve_app_identity` 外层 `.app` 包路径归并、`pid_belongs_to_app` 防 PID 复用校验，以及全系统运行中 PID 快照扫描 |
| [daemon/src/monitor.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/monitor.rs) | 全局物理网卡 1 秒采样（60 秒 `VecDeque<SpeedPoint>` 历史）、`NetworkStatistics` 事件驱动流采集、`EPID` 归因、未绑定端口快探、重试风暴检测，以及 `nettop` PTY 自动降级 |
| [daemon/src/shaper.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/shaper.rs) | `ShaperEngine`：合并 `ntstat` 实时端口与 `proc_pidfdinfo` 校验兜底、分配双向 `dnctl` 管道、按变更热加载 `com.apple/nnshaper` PF 规则（Fast-Fail 断网 + 风暴黑洞保护） |
| [daemon/src/config.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/config.rs) | 规则与总开关持久化（`/Library/Application Support/nnShaper/state.json`） |
| [daemon/src/protocol.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/protocol.rs) | Unix Socket NDJSON 请求/响应及快照数据结构定义 |
| [daemon/src/server.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/server.rs) | 非阻塞 `UnixListener` 接收端、每连接独立线程调度与 JSON-RPC 分发 |
| [daemon/src/bin/nnshaper/](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/bin/nnshaper) | 零新增依赖的 `nnshaper` 命令行客户端（免 `sudo` 访问 Unix Socket） |
| [app/Sources/nnShaper/](file:///Users/nachr-dev/pj/nnMonitor/app/Sources/nnShaper) | 原生 SwiftUI + AppKit 菜单栏客户端（`NSStatusItem`、`NSPopover`、Settings `NSWindow`、`AppStore`、`DaemonClient`、`LocalMonitor`） |
| [scripts/](file:///Users/nachr-dev/pj/nnMonitor/scripts) | `bundle-app.sh`（`.app` 打包与签名）、`package-dmg.sh`（`arm64` DMG 打包）、`make-icns.sh`（图标转换）、`install-daemon.sh` / `uninstall-daemon.sh`（详见 [BUILD.md](BUILD.md)） |
| [assets/](file:///Users/nachr-dev/pj/nnMonitor/assets) | 已合成的 1024×1024 HIG 圆角矩形图标 `AppIcon.png` 与全尺寸 `AppIcon.icns` |

---

## 3. 当前实现方案详解

### 3.1 Rust 守护进程并发模型与生命周期
[daemon/src/main.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/main.rs) 启动后先加载 `state.json` 持久化规则并立即同步一次 PF，随后围绕共享状态 `Arc<Mutex<MonitorState>>` 与 `Arc<Mutex<ShaperEngine>>` 运行 4 个核心工作单元：
1. **`NetworkStatistics`（`ntstat`）事件驱动采集（`start_ntstat_collector`）与 `nettop` 自动降级（`spawn_nettop_collector`）**：
   - **主路径（`ntstat-event-driven`）**：动态 `dlopen` `/System/Library/PrivateFrameworks/NetworkStatistics.framework/NetworkStatistics`（`NStatManager*`），通过独立串行 GCD 队列订阅全系统 TCP/UDP socket 生命周期与字节计数，并通过 `dispatch_set_finalizer_f` 保证异步 cancel 回调彻底排空后再释放上下文。当受控应用（`watched_rule_apps`）发生 socket 新增、端口绑定或移除时，立即通过 channel 发送 `ShaperSignal::FlowChanged` 唤醒整形线程。
   - **降级路径（`nettop-fallback`）**：若当前系统无法加载 `NetworkStatistics` 或订阅失败，自动回退至 `openpty` 启动 `/usr/bin/nettop -P -L 0 -s 1 -n -d -J bytes_in,bytes_out`（关闭 `ECHO`/`ONLCR` 启用行缓冲、配合 50ms `poll` 空闲提交与首帧累计值丢弃），异常退出后休眠 2 秒重启。
2. **网卡采样与周期提交线程（`spawn_interface_sampler`）**：
   - 每 **1 秒** 调用 64 位 `ffi::global_if_bytes()` 计算物理网卡总收发字节差值，更新 `global_rx_bps` / `global_tx_bps`、会话累计流量，并写入固定长度为 **60** 的 `VecDeque<SpeedPoint>` 环形历史缓冲。
   - **`ntstat` 模式**：在第 `900ms` 调用 `stream.request_update()` 刷新全量流量计数，于第 `1000ms` 提交速率样本（`flush_ntstat_sample`）并执行 `prune_stale_running_pids()` 清理已退出或被复用的 PID，无需每 2 秒全系统扫描 PID 表。
   - **`nettop` 降级模式**：保留每 **2 秒**（`tick_count % 2 == 0`）执行一次 `snapshot_running_app_pids()` 全系统 PID 扫描，确保提前捕获受控应用派生的子进程端口。
3. **事件驱动规则同步线程（`shaper_handle`）**：
   - **`ntstat` 主路径**：阻塞等待 `ShaperSignal::FlowChanged`，通过**前沿令牌桶**控制 `pfctl` 调用频率——`SHAPER_BURST_TOKENS = 2` 允许首两次突发事件 **0ms 立即下发**，持续高频事件按 `SHAPER_COOLDOWN = 20ms` 合并（持续峰值封顶 `≤ 50 次/秒`）。
   - **未绑定端口快探**：当受控应用持有刚创建、尚未完成 `connect()`/`bind()` 的 socket（`local_port == 0`）时，在 `UNBOUND_PROBE_WINDOW = 500ms` 内每 **25ms**（`UNBOUND_PROBE_INTERVAL`）主动调用 `request_descriptions()` 并同步端口，避免等待下一次 1 秒计数刷新。
   - **空闲兜底与降级模式**：`ntstat` 模式下空闲兜底超时为 **2 秒**（仅在存在活跃规则时执行校验同步）；`nettop` 降级模式下退化为 **250ms** 周期轮询。客户端通过 `set_rule` / `set_enabled` / `reset_all` 下发变更时仍会在请求线程中立即触发同步。
4. **Unix Socket 服务端与四步有序退出（`server.rs` / `main.rs`）**：
   - `UnixListener` 设非阻塞轮询 `running` 标志，但 `accept()` 成功后立即将客户端 `UnixStream` 显式切回阻塞模式（`stream.set_nonblocking(false)`），避免 macOS 上子 Socket 继承 `O_NONBLOCK` 导致 `read_line` 误报 `WouldBlock` 断连；单次读写超时 5 秒。
   - 以 `root` 运行时，通过 `nn_chown_staff` 将 `/var/run/nnshaper.sock` 属组设为 `staff`（GID `20`）并设权限为 `0o660`，使普通桌面登录用户下的 `nnShaper.app` 与 `nnshaper` CLI 无需提权即可连接通信。
   - 收到 `SIGINT` / `SIGTERM` 后按严格顺序退出：① `running = false` → ② 显式调用 `ntstat_stream.stop()`（工作线程仅持有 `Weak<NtstatStream>`，确保停机具有唯一权威性并断开 `shaper_tx`） → ③ 若处于 `nettop` 降级模式则向子进程发送 `SIGTERM`，并 `join()` 全部可能访问 `ShaperEngine` 的工作线程 → ④ 调用 `shaper.shutdown()` 清空 `com.apple/nnshaper` 锚点、删除已创建的 `dnctl` 管道、执行 `pfctl -X <token>` 归还 PF 引用计数并清理 socket 文件。

### 3.2 Darwin C Shim 与多进程归并
- **系统状态读取（[daemon/src/darwin_net.c](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/darwin_net.c)）**：
  - **进程与路径枚举**：使用标准 `<libproc.h>` API `proc_listallpids` 和 `proc_pidpath`，不依赖私有内核符号。
  - **活跃端口提取（`nn_pid_inet_ports`）**：调用 `proc_pidinfo(..., PROC_PIDLISTFDS, ...)` 遍历进程文件描述符，筛选 `PROX_FDTYPE_SOCKET` 后通过 `proc_pidfdinfo(..., PROC_PIDFDSOCKETINFO, ...)` 提取 IPv4/IPv6 的本地端口（`insi_lport`）和协议类型（TCP `6` / UDP `17`）。对于 TCP 显式过滤 `TSI_S_LISTEN` 与 `TSI_S_CLOSED` 状态并忽略 `lport == 0`，避免误把监听端口或未绑定 socket 纳入整形规则。
  - **全局物理网卡筛选（`nn_global_if_bytes`）**：基于 `if_nameindex` 与 `sysctl` 64 位 `IFMIB_IFDATA`（`struct ifmibdata`）读取 `ifi_ibytes` / `ifi_obytes`（避免 32 位 4 GB 计数器溢出回绕），并优先通过 `SCDynamicStore` 查询 `State:/Network/Global/IPv4` / `IPv6` 的 `PrimaryInterface`；仅统计 `IFF_UP | IFF_RUNNING` 且非 `IFF_LOOPBACK` 接口，并过滤掉 `lo`、`awdl`、`llw`、`anpi`、`anri`、`bridge`、`gif`、`stf`、`utun`、`ap`、`nan`、`XHC` 等虚拟或隧道前缀，防止主网卡统计与代理 `utun` 发生流量重复计算。
- **外层 `.app` 归并、`EPID` 归因与防复用校验（[daemon/src/process.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/process.rs)）**：
  - `resolve_app_identity` 从可执行文件路径根部逐级遍历路径组件，命中**第一个**以 `.app` 结尾的目录即作为 `app_id`（例如将 `/Applications/Google Chrome.app/Contents/Frameworks/.../Helpers/Google Chrome Helper (Renderer).app/...` 归并至 `/Applications/Google Chrome.app`）。
  - **`EPID`（Effective PID）归因**：对于代理应用发起连接的系统 XPC Helper（如 `WebKit.Networking`），`monitor.rs` 优先结合 `ntstat` 上报的 `epid` 与 `pid` 归并回宿主 `.app`（当宿主命中受控规则或 `pid` 位于 `/System/Library/` 时优先取 `epid`），确保限速与断网规则覆盖真实发起方。
  - **防 PID 复用校验**：`ShaperEngine::sync_with_inputs` 与 `prune_stale_running_pids` 均调用 `process::pid_belongs_to_app(pid, app_id)` 重新核对可执行文件路径归属，避免进程退出且 PID 被系统回收复用后误伤其他应用。
  - 对于无 `.app` 包壳的命令行工具（如 `/usr/bin/curl`），归一为 `bin:<executable_name>`；若短命进程在路径解析前已退出，则回退使用采集端上报的进程名。

### 3.3 内核级流量整形与断网引擎（`pf` + `dummynet`）
macOS 默认的 `/etc/pf.conf` 原生预留了以下两个系统级子锚点挂载点：
- `dummynet-anchor "com.apple/*"`
- `anchor "com.apple/*"`

[daemon/src/shaper.rs](file:///Users/nachr-dev/pj/nnMonitor/daemon/src/shaper.rs) 利用这一系统特性，在不修改 `/etc/pf.conf`、也**绝不执行 `pfctl -F all` 清空主规则表**的前提下，通过子锚点 `com.apple/nnshaper` 独立托管全部规则：

1. **引用计数式 PF 开关**：
   - 首次加载规则时执行 `/sbin/pfctl -E`，从输出中解析系统分配的引用计数 Token；关闭时仅以 `pfctl -X <token>` 释放自身引用，不会影响 macOS 自带防火墙或第三方工具的 PF 状态。
2. **Pipe 分配与无感知动态调速**：
   - 管道编号从 `PIPE_BASE = 200` 起步，每个限速应用分配一对连续管道：下载管道 `base`、上传管道 `base + 1`。
   - 速率转换 `bps_to_kbit` 将字节速率转为 `Kbit/s`，范围钳制在 **`8 Kbit/s` – `2,100,000 Kbit/s`（`2.10 Gbps` / `262,500,000 B/s`）**，规避 XNU `dn_pipe.bandwidth` 有符号 32 位整数（`INT32_MAX`）溢出。
   - 根据带宽档位自适应配置 `queue`（`pipe_queue_arg`：`< 50 Mbit/s` 使用 `50` 槽，`≥ 50/200/600 Mbit/s` 分别为 `256Kbytes` / `512Kbytes` / `960Kbytes`）。
   - 仅当目标速率与 `active_pipe_kbits` 缓存不一致时，才调用 `dnctl pipe <id> config bw <kbit>Kbit/s queue <queue>`；**调整限速带宽无需重载 PF 规则，也不会中断现有 TCP 长连接**。
3. **基于本地源端口的精准规则与 Diff 热加载**：
   - 对受控应用合并 `ntstat` 实时上报端口与 `proc_pidfdinfo` 校验后的活跃本地 TCP/UDP 端口集合，生成规则：
     - **下载限速**：`dummynet in quick proto <tcp|udp> from any to any port ... pipe <dl_pipe>`
     - **上传限速**：`dummynet out quick proto <tcp|udp> from any port ... to any pipe <ul_pipe>`
     - **完全断网（默认 Fast-Fail）**：出站分别生成 `block return-rst out quick proto tcp ...` 与 `block return out quick proto udp ...`（同时覆盖 IPv4 ICMP 与 IPv6 ICMPv6 不可达，让应用立即失败而非挂起等待超时）；入站生成 `block drop in quick proto <tcp|udp> ...`。
     - **重试风暴黑洞保护**：若被拦截应用在 `1 秒`（`STORM_WINDOW`）内新建超过 `30` 个端口（`STORM_NEW_PORT_THRESHOLD`），自动将该应用切换为静默双向 `block drop quick` 持续 `10 秒`（`STORM_BLACKHOLE_DURATION`），借助内核 TCP 指数退避让死循环重连在 0% CPU 下休眠。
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
  - 配置 `LSUIElement = true` 作为纯菜单栏应用运行（不占 Dock 栏图标），由 `NSStatusItem` 渲染双行等宽网速文本，点击弹出 `NSPopover`（集成 `Active / Limited / Blocked` 过滤、支持滚动与悬停冻结排序的应用列表、60s 双线 Sparkline、对数刻度限速滑块、常用预设档位及断网开关），并通过独立 `NSWindow` 提供设置页面（中英文切换、单位切换、用户级 `LaunchAgents` 开机自启 `~/Library/LaunchAgents/dev.nachr.nnshaper.plist`、Daemon 一键安装/卸载）。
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
| **当前方案：`NetworkStatistics (ntstat)` + `libproc` + `pf`/`dummynet`（含 `nettop` 降级）** | **是** | **是** | **是** | 高（进程/Bundle/`EPID` 归并） | 原生内核级 TCP/UDP 限速与断网 | **采用** |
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
1. **旁路异步拦截与「首包无法 100% 阻断」的架构边界**：虽然守护进程已由早期 250ms 轮询升级为 `NetworkStatistics` 事件驱动（前沿令牌桶首两次突发 0ms 响应 + 20ms 合并 + 25ms 未绑定端口快探），将新连接发现延迟压缩至毫秒级，但仍属于旁路获取本地端口后再异步调用 `pfctl` 下发规则，无法像 `NEFilterDataProvider` 那样在内核发包前同步阻塞判决首包。因此对于被 `block` 的应用，新建短连接的首个数据包（如 TCP `SYN`、单次短 UDP/DNS 请求或极短命进程的小包传输）可能在规则生效前的毫秒级窗口内已经发出，随后报文才会被拦截切断；`nnShaper` 定位为日常带宽整形与常规断网工具，不替代零首包防泄漏型安全防火墙。
2. **本地回环代理（`127.0.0.1`）场景的局限**：macOS 默认 `/etc/pf.conf` 含有 `set skip on lo0`，导致访问 `127.0.0.1:<port>` 本地代理的流量默认绕过 `pf` 锚点，且在全局流经本地代理端口时 `nettop` 也会体现代理进程本身的转发吞吐。后续计划针对该场景调研轻量级透明回环协同机制，在保持用户零感知的前提下补全代理后流量归因与整形。
3. **后续功能演进**：规则持久化（`state.json`）、离线应用预设（`+` 选择 `/Applications` 应用）与免 `sudo` CLI（`nnshaper`）已完成；后续可继续演进独立 Dashboard 历史报表、CLI `watch` 实时终端监控、规则导入导出以及 zsh 自动补全脚本。
4. **Swift 6 并发告警清理**：[AppStore.swift](file:///Users/nachr-dev/pj/nnMonitor/app/Sources/nnShaper/AppStore.swift) 在 `workerQueue.async` 闭包中访问 `@MainActor` 隔离的 `daemonClient` / `localMonitor` 存在非致命编译告警，后续可通过捕获局部变量并标记 `@unchecked Sendable`（两者内部均已使用 `NSLock` 保护）消除告警。
