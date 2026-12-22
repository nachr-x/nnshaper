# nnShaper 技术架构与设计方案

> **nnShaper**（Native Network Shaper）是一款面向 **macOS 与 Windows（x64）** 的开源桌面网络监控与按应用内核级限速/断网工具。本文档记录了当前 macOS 与 Windows 双端实现架构、关键平台适配细节，并对比总结了项目评估过的备选技术路线。

---

## 1. 项目目标与设计约束

### 1.1 核心功能目标
1. **常驻实时网速指示器**：
   - **macOS**：在菜单栏以紧凑的双行等宽数字实时展示全局上传/下载速率（`↑ ...` / `↓ ...`）。
   - **Windows**：提供系统托盘入口，并支持可开关的独立桌面无阴影透明悬浮胶囊条（`80 × 36` 逻辑像素，垂直双行速率、可选「低调单色灰」、事件驱动全屏自动隐藏与边缘磁吸）。
2. **按应用维度实时监控与管控**：
   - **macOS**：将多进程架构应用（如 Chrome、Electron 的 Helper / Renderer / XPC 子进程）归并至外层 `.app` Bundle 统计实时吞吐与会话累计流量。
   - **Windows**：按规范化可执行文件路径归并多进程流量，并提取 PE 版本资源（`FileDescription` / `ProductName`）作为友好显示名。
   - 双端均支持按应用独立设置下载限速、上传限速及一键断网（`Block Network`）。

### 1.2 硬性工程约束
- **零付费代码签名证书**：
  - **macOS**：无需付费 Apple Developer Program 账号（$99/年），源码与构建产物可本地编译运行，不依赖 Apple 签发的特殊 Entitlements。
  - **Windows**：无需购买 EV 内核驱动签名证书，复用由微软 WHQL 签名的开源 `WinDivert64.sys`（`2.2.2-A`），原生兼容 Secure Boot 与内存完整性（HVCI）。
- **保持系统安全策略开启**：macOS 保持 SIP（System Integrity Protection）开启，不依赖已废弃的 `kext`；Windows 无需开启测试签名模式（Test Signing）。
- **与现有 VPN / 代理软件无感共存**：用户可能同时运行 Clash / Surge TUN 模式、Tailscale、公司 VPN 或局域网透明网关代理。双端均不创建虚拟网卡、不劫持系统默认路由——macOS 使用隔离 `pf` 子锚点 `com.apple/nnshaper`，Windows 使用 WFP + 定向端口级 `WinDivert` 过滤器。
- **纯开源可复现构建**：
  - **macOS**：仅需 Xcode Command Line Tools（`swift`、`clang`）与 Rust 工具链（`cargo`），无需完整版 `Xcode.app`。
  - **Windows**：仅需 Rust、Node.js（`npm.cmd`）、VS 2022 Build Tools（含 Windows SDK）及 WinDivert `2.2.2-A` SDK，通过 [scripts/build-windows.ps1](../scripts/build-windows.ps1) 一键构建便携 `exe` 与 NSIS 安装包。

---

## 2. 总体架构与模块划分

双端均遵循**用户态 UI + 特权后台守护进程**的 C/S 分离架构，并复用同一套 NDJSON IPC 协议定义（[daemon/src/protocol.rs](../daemon/src/protocol.rs)）与规则持久化格式（[daemon/src/config.rs](../daemon/src/config.rs)）：

| 维度 | macOS 端 | Windows 端（x64） |
| --- | --- | --- |
| **IPC 通道** | Unix Domain Socket（`/var/run/nnshaper.sock`，`root:staff 0660`） | Overlapped Named Pipe（`\\.\pipe\nnshaper`，SDDL 授权 `AU` 读写） |
| **后台服务** | `LaunchDaemon`（`dev.nachr.nnshaperd`，`root`） | Windows Service（`nnshaperd`，`LocalSystem`，开机自启） |
| **流量采集** | `NetworkStatistics` 事件驱动（`nettop` PTY 降级）+ `IFMIB_IFDATA` | ETW `Microsoft-Windows-Kernel-Network` + `GetIfTable2` / `GetBestRoute2` |
| **断网引擎** | `pf` 子锚点 `com.apple/nnshaper`（Fast-Fail + 风暴黑洞） | WFP 动态会话 4 层 `ALE_AUTH_CONNECT/RECV_ACCEPT`（内核同步首包阻断） |
| **限速引擎** | `dnctl` 双向管道（`8 Kbit/s` – `2.10 Gbps`） | WinDivert `2.2.2-A`（`FLOW` 追踪 + 定向 `NETWORK` + `PacerQueue` 令牌桶） |
| **应用归因** | 外层 `.app` Bundle + `EPID` 归因 + `pid_belongs_to_app` 校验 | 规范化 exe 路径（小写键）+ PE 版本资源（`FileDescription`/`ProductName`） |
| **桌面 UI** | 原生 SwiftUI + AppKit（`NSStatusItem` + `NSPopover` + `NSWindow`） | Tauri v2 + React/TS + WebView2（托盘 + `popover` + `pill` + `settings`） |
| **规则持久化** | `/Library/Application Support/nnShaper/state.json` | `C:\ProgramData\nnShaper\state.json` |
| **CLI 客户端** | `nnshaper`（免 `sudo` 访问 Unix Socket） | 暂不包含（一期聚焦桌面端） |

### 2.1 架构拓扑

#### 2.1.1 macOS 架构拓扑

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

#### 2.1.2 Windows 架构拓扑

```mermaid
flowchart TB
    subgraph winUser["用户态（普通权限）"]
        winApp["nnshaper-win.exe (Tauri v2 + React/TS + WebView2)"]
        winViews["popover / pill / settings 三窗口视图"]
        winLocal["LocalMonitor (pipe_client.rs IP Helper 降级采样)"]
        winPipeClient["pipe_client.rs (Named Pipe NDJSON 客户端)"]
        winApp --> winViews
        winApp --> winPipeClient
        winApp -.->|"Service 未安装或断开时降级"| winLocal
    end

    pipe["\\\\.\\pipe\\nnshaper (Named Pipe, SDDL 授权 AU 读写)"]
    winPipeClient <-->|"NDJSON RPC (1s 轮询 / 控制指令)"| pipe

    subgraph winService["特权后台服务 (Windows Service: nnshaperd, LocalSystem)"]
        wService["service.rs (SCM 生命周期 + C:\\ProgramData\\nnShaper\\bin Staging)"]
        wServer["server.rs (Overlapped Named Pipe 并发服务)"]
        wMonitor["monitor.rs (ETW 实时采集 + 1s 网卡采样 + 60s 历史)"]
        wProcess["process.rs (路径规范化 + PE 版本资源 + 存量端口枚举)"]
        wConfig["config.rs (state.json 原子持久化)"]
        wWfp["wfp.rs (WFP 动态会话 4 层断网规则)"]
        wShaper["shaper.rs (FLOW 追踪 + 定向 NETWORK + PacerQueue 令牌桶)"]

        pipe <--> wServer
        wService --> wServer
        wService --> wMonitor
        wService --> wShaper
        wServer --> wMonitor
        wServer --> wShaper
        wServer --> wConfig
        wMonitor --> wProcess
        wShaper --> wWfp
        wShaper --> wProcess
    end

    subgraph winKernel["Windows 内核与系统组件"]
        etw["ETW (Microsoft-Windows-Kernel-Network)"]
        iphlp["IP Helper (GetIfTable2 / GetBestRoute2 / ExtendedTcp/UdpTable)"]
        wfpSys["WFP ALE 层 (CONNECT/RECV_ACCEPT V4/V6)"]
        wdSys["WinDivert64.sys (WHQL 签名 2.2.2-A, FLOW + 定向 NETWORK)"]

        wMonitor --> etw
        wMonitor --> iphlp
        winLocal --> iphlp
        wProcess --> iphlp
        wWfp --> wfpSys
        wShaper --> wdSys
    end
```

### 2.2 双运行模式设计
- **Monitor Only（零特权只读模式）**：
  - **macOS**：当 `/var/run/nnshaper.sock` 不可用时，`AppStore` 自动切换至 `LocalMonitor.swift` 采样全局网卡与 `nettop` 进程速率；触发限速/断网时引导用户在 Settings 中一键安装守护进程。
  - **Windows**：当 `\\.\pipe\nnshaper` 不可达时，`win-app/src-tauri/src/pipe_client.rs` 中的 `LocalMonitor` 自动降级为调用 `GetBestRoute2` + `GetIfTable2` 采样主网卡全局速率与 60 秒历史（无逐应用进程列表），并在界面引导用户安装后台服务。
- **Kernel Shaper（内核整形模式）**：
  - **macOS**：通过 UI 内置按钮或 `make install-daemon` 执行 `scripts/install-daemon.sh`，将 `nnshaperd` 安装至 `/usr/local/bin/nnshaperd` 并注册为系统级 `LaunchDaemon`（`/Library/LaunchDaemons/dev.nachr.nnshaperd.plist`），以 `root` 身份常驻。
  - **Windows**：UI 通过 `ShellExecuteExW("runas")` 触发一次 UAC 提权执行 `nnshaperd.exe --install-service`，自动将 `nnshaperd.exe`、`WinDivert.dll`、`WinDivert64.sys` 复制至独立 Staging 目录 `C:\ProgramData\nnShaper\bin`，并注册为 `LocalSystem` 自动启动的 Windows Service（`nnshaperd`）。

### 2.3 代码目录与职责清单

**跨平台共享层**

| 路径 | 角色 / 模块职责 |
| --- | --- |
| [daemon/src/main.rs](../daemon/src/main.rs) | 平台条件编译分发入口（macOS 入口与四步优雅退出；Windows 委托 `windows/service.rs`） |
| [daemon/src/lib.rs](../daemon/src/lib.rs) | 库导出：按目标平台挂载 `process` 模块，共享 `protocol` 定义 |
| [daemon/src/protocol.rs](../daemon/src/protocol.rs) | NDJSON 请求/响应（`Request` / `Response`）及快照数据结构（`DaemonSnapshot`、`AppRule`、`AppTrafficEntry`） |
| [daemon/src/config.rs](../daemon/src/config.rs) | 跨平台规则与总开关原子持久化（macOS `/Library/Application Support/nnShaper/state.json`；Windows `C:\ProgramData\nnShaper\state.json`） |
| [daemon/build.rs](../daemon/build.rs) | 构建脚本：macOS 用 `clang -fblocks` 编译 `darwin_net.c`；Windows 链接 `WINDIVERT_DIR` 下的 `WinDivert.lib` 与 `version.lib` |

**macOS 端**

| 路径 | 角色 / 模块职责 |
| --- | --- |
| [daemon/src/darwin_net.c](../daemon/src/darwin_net.c) | C Shim：封装 `<libproc.h>`、64 位 `IFMIB_IFDATA`、`SCDynamicStore` 主网卡查询及 `dlopen` `NetworkStatistics.framework` + GCD 回调 |
| [daemon/src/ffi.rs](../daemon/src/ffi.rs) | Rust 安全 FFI 包装层 |
| [daemon/src/process.rs](../daemon/src/process.rs) | `resolve_app_identity` 外层 `.app` 归并、`pid_belongs_to_app` 防复用校验及运行中 PID 快照 |
| [daemon/src/monitor.rs](../daemon/src/monitor.rs) | 物理网卡 1 秒采样（60s 历史）、`NetworkStatistics` 事件驱动流采集、`EPID` 归因、未绑定端口快探与 `nettop` PTY 自动降级 |
| [daemon/src/shaper.rs](../daemon/src/shaper.rs) | `ShaperEngine`：合并 `ntstat` 与 `proc_pidfdinfo` 端口、双向 `dnctl` 管道、按变更热加载 `com.apple/nnshaper` PF 规则（Fast-Fail + 风暴黑洞） |
| [daemon/src/server.rs](../daemon/src/server.rs) | 非阻塞 `UnixListener` 接收端、每连接独立线程调度与 JSON-RPC 分发 |
| [daemon/src/bin/nnshaper/](../daemon/src/bin/nnshaper) | 零新增依赖的 `nnshaper` 命令行客户端（免 `sudo` 访问 Unix Socket） |
| [app/Sources/nnShaper/](../app/Sources/nnShaper) | 原生 SwiftUI + AppKit 菜单栏客户端（`NSStatusItem`、`NSPopover`、Settings `NSWindow`、`AppStore`、`DaemonClient`、`LocalMonitor`） |

**Windows 端**

| 路径 | 角色 / 模块职责 |
| --- | --- |
| [daemon/src/windows/service.rs](../daemon/src/windows/service.rs) | Windows Service 注册/卸载/运行入口、`--console` / `--service` / auto 回退与 `C:\ProgramData\nnShaper\bin` Staging 部署 |
| [daemon/src/windows/server.rs](../daemon/src/windows/server.rs) | Overlapped Named Pipe（`\\.\pipe\nnshaper`）并发服务端、SDDL 安全描述符与 5 秒读写超时控制 |
| [daemon/src/windows/monitor.rs](../daemon/src/windows/monitor.rs) | ETW `Microsoft-Windows-Kernel-Network` 实时逐应用采集、PID 缓存与 1 秒对齐 `GetIfTable2` 网卡采样 |
| [daemon/src/windows/process.rs](../daemon/src/windows/process.rs) | 路径规范化（大小写不敏感键）、PE 版本资源（`FileDescription`/`ProductName`）提取与存量 TCP/UDP 端口枚举 |
| [daemon/src/windows/wfp.rs](../daemon/src/windows/wfp.rs) | WFP 动态会话（`FWPM_SESSION_FLAG_DYNAMIC`）与 4 层 ALE 阻塞规则事务性同步（零首包断网） |
| [daemon/src/windows/shaper.rs](../daemon/src/windows/shaper.rs) | `ShaperEngine`：`FLOW` 层端口追踪 + 动态定向 `NETWORK` 过滤 + `PacerQueue` 最小堆令牌桶整形 |
| [daemon/src/windows/windivert.rs](../daemon/src/windows/windivert.rs) | `WinDivert.dll` FFI 声明、结构体布局静态断言与零分配 IPv4/IPv6 包头解析器 |
| [win-app/src-tauri/src/](../win-app/src-tauri/src) | Tauri v2 Rust 宿主：`lib.rs`（托盘、DWM 与 `pill_wnd_proc` 子类化、`SetWinEventHook` 全屏检测、1s 广播）、`commands.rs`（IPC 与磁吸拖拽）、`system.rs`（设置、自启、UAC、全屏判定）、`pipe_client.rs`（Pipe 客户端 + `LocalMonitor` 降级）、`icon_extract.rs`（exe 图标提取缓存） |
| [win-app/src-tauri/build.rs](../win-app/src-tauri/build.rs) | 嵌入 `PerMonitorV2, PerMonitor` DPI 感知 manifest 与 `version.lib` 链接 |
| [win-app/src/](../win-app/src) | React + TypeScript 三视图前端：`PopoverApp.tsx`（主面板）、`PillApp.tsx`（独立悬浮胶囊条）、`SettingsApp.tsx`（设置页）及中英双语 `i18n.ts` |

**构建脚本与资源**

| 路径 | 角色 / 模块职责 |
| --- | --- |
| [scripts/](../scripts) | macOS：`bundle-app.sh`、`package-dmg.sh`、`make-icns.sh`、`install-daemon.sh` / `uninstall-daemon.sh`；Windows：[build-windows.ps1](../scripts/build-windows.ps1)（详见 [BUILD.md](BUILD.md)） |
| [assets/](../assets) | 已合成的 1024×1024 HIG 圆角矩形图标 `AppIcon.png` 与全尺寸 `AppIcon.icns` |

---

## 3. macOS 端实现方案详解

### 3.1 Rust 守护进程并发模型与生命周期
[daemon/src/main.rs](../daemon/src/main.rs) 启动后先加载 `state.json` 持久化规则并立即同步一次 PF，随后围绕共享状态 `Arc<Mutex<MonitorState>>` 与 `Arc<Mutex<ShaperEngine>>` 运行 4 个核心工作单元：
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
- **系统状态读取（[daemon/src/darwin_net.c](../daemon/src/darwin_net.c)）**：
  - **进程与路径枚举**：使用标准 `<libproc.h>` API `proc_listallpids` 和 `proc_pidpath`，不依赖私有内核符号。
  - **活跃端口提取（`nn_pid_inet_ports`）**：调用 `proc_pidinfo(..., PROC_PIDLISTFDS, ...)` 遍历进程文件描述符，筛选 `PROX_FDTYPE_SOCKET` 后通过 `proc_pidfdinfo(..., PROC_PIDFDSOCKETINFO, ...)` 提取 IPv4/IPv6 的本地端口（`insi_lport`）和协议类型（TCP `6` / UDP `17`）。对于 TCP 显式过滤 `TSI_S_LISTEN` 与 `TSI_S_CLOSED` 状态并忽略 `lport == 0`，避免误把监听端口或未绑定 socket 纳入整形规则。
  - **全局物理网卡筛选（`nn_global_if_bytes`）**：基于 `if_nameindex` 与 `sysctl` 64 位 `IFMIB_IFDATA`（`struct ifmibdata`）读取 `ifi_ibytes` / `ifi_obytes`（避免 32 位 4 GB 计数器溢出回绕），并优先通过 `SCDynamicStore` 查询 `State:/Network/Global/IPv4` / `IPv6` 的 `PrimaryInterface`；仅统计 `IFF_UP | IFF_RUNNING` 且非 `IFF_LOOPBACK` 接口，并过滤掉 `lo`、`awdl`、`llw`、`anpi`、`anri`、`bridge`、`gif`、`stf`、`utun`、`ap`、`nan`、`XHC` 等虚拟或隧道前缀，防止主网卡统计与代理 `utun` 发生流量重复计算。
- **外层 `.app` 归并、`EPID` 归因与防复用校验（[daemon/src/process.rs](../daemon/src/process.rs)）**：
  - `resolve_app_identity` 从可执行文件路径根部逐级遍历路径组件，命中**第一个**以 `.app` 结尾的目录即作为 `app_id`（例如将 `/Applications/Google Chrome.app/Contents/Frameworks/.../Helpers/Google Chrome Helper (Renderer).app/...` 归并至 `/Applications/Google Chrome.app`）。
  - **`EPID`（Effective PID）归因**：对于代理应用发起连接的系统 XPC Helper（如 `WebKit.Networking`），`monitor.rs` 优先结合 `ntstat` 上报的 `epid` 与 `pid` 归并回宿主 `.app`（当宿主命中受控规则或 `pid` 位于 `/System/Library/` 时优先取 `epid`），确保限速与断网规则覆盖真实发起方。
  - **防 PID 复用校验**：`ShaperEngine::sync_with_inputs` 与 `prune_stale_running_pids` 均调用 `process::pid_belongs_to_app(pid, app_id)` 重新核对可执行文件路径归属，避免进程退出且 PID 被系统回收复用后误伤其他应用。
  - 对于无 `.app` 包壳的命令行工具（如 `/usr/bin/curl`），归一为 `bin:<executable_name>`；若短命进程在路径解析前已退出，则回退使用采集端上报的进程名。

### 3.3 内核级流量整形与断网引擎（`pf` + `dummynet`）
macOS 默认的 `/etc/pf.conf` 原生预留了以下两个系统级子锚点挂载点：
- `dummynet-anchor "com.apple/*"`
- `anchor "com.apple/*"`

[daemon/src/shaper.rs](../daemon/src/shaper.rs) 利用这一系统特性，在不修改 `/etc/pf.conf`、也**绝不执行 `pfctl -F all` 清空主规则表**的前提下，通过子锚点 `com.apple/nnshaper` 独立托管全部规则：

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

### 3.4 跨平台共享 IPC 协议
macOS 客户端/CLI 通过 Unix Domain Socket（`/var/run/nnshaper.sock`）、Windows 桌面端通过 Named Pipe（`\\.\pipe\nnshaper`）交换同一套以换行符分隔的 JSON（NDJSON），定义于 [daemon/src/protocol.rs](../daemon/src/protocol.rs)：
- **控制指令（`Request`）**：
  - `ping`：探测守护进程存活、版本及 `shaper_available` / `enabled` 状态。
  - `get_snapshot`：获取完整快照 `DaemonSnapshot`（主网卡名称、全局收发速率、会话累计字节、60 秒历史序列、以及按实时速率与规则优先级排序的最多 50 条 `AppTrafficEntry`）。
  - `set_rule`：按 `app_id` 设置/清除 `download_limit_bps`、`upload_limit_bps` 与 `blocked`（三者均为空/false 时自动移除规则）。
  - `reset_all`：清空所有限速与断网规则。
  - `set_enabled`：总开关，暂停或恢复所有已配置的整形规则。

### 3.5 菜单栏客户端与 CLT 无宏编译适配
- **UI 结构（[app/Sources/nnShaper/](../app/Sources/nnShaper)）**：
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

## 4. Windows 端适配与实现方案详解

Windows 端复用 `daemon/src/protocol.rs` 与 `daemon/src/config.rs`，通过 `daemon/src/windows/` 实现等价的特权后台服务，并通过 `win-app/`（Tauri v2 + React/TS + WebView2）提供系统托盘、主弹窗、悬浮网速胶囊条与设置界面。

### 4.1 Windows Service 生命周期、Staging 隔离与 Named Pipe IPC
- **多模式入口（[daemon/src/windows/service.rs](../daemon/src/windows/service.rs)）**：
  - 支持 `--service`、`--console`、`--install-service`、`--uninstall-service` 与默认 `auto` 模式。`auto` 模式下优先调用 `service_dispatcher::start("nnshaperd", ...)`，若捕获 `ERROR_FAILED_SERVICE_CONTROLLER_CONNECT`（`1063`）则自动回退到前台控制台模式（配合 `SetConsoleCtrlHandler` 优雅退出），便于本地开发调试。
  - 服务注册为 `ServiceStartType::AutoStart`、账户为 `LocalSystem`（服务名 `nnshaperd`）。
- **Staging 隔离部署（解决覆盖安装文件锁）**：
  - NSIS 安装包以 `currentUser` 模式安装至 `%LOCALAPPDATA%\nnShaper\`，若服务直接从安装包 `resources\daemon\` 加载，运行中的服务会锁定 `WinDivert.dll` / `WinDivert64.sys`，导致用户覆盖升级时报错（`Error opening file for writing: WinDivert.dll`）。
  - 因此 `--install-service` 会先调用 `wait_for_service_stopped` 停止旧服务并等待句柄释放（最长约 6 秒 + 200ms 宽限），再将 `nnshaperd.exe`、`WinDivert.dll`、`WinDivert64.sys` 复制到独立目录 `C:\ProgramData\nnShaper\bin`，让 SCM 仅从 Staging 目录启动服务；`--uninstall-service` 会反向停止、删除服务并尽力清理 Staging 文件。
- **Overlapped Named Pipe IPC（[daemon/src/windows/server.rs](../daemon/src/windows/server.rs)）**：
  - 管道路径为 `\\.\pipe\nnshaper`，使用 `PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED`，读写操作均配合独立事件对象执行 **5 秒**（`IO_TIMEOUT_MS = 5000`）超时等待，防止异常客户端挂起服务线程。
  - 通过 `ConvertStringSecurityDescriptorToSecurityDescriptorW` 配置 SDDL：`D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;AU)`，授予 `LocalSystem` 与管理员组完全权限、已登录普通用户（`AU`）读写权限，使非提权桌面 GUI 无需管理员权限即可与 `LocalSystem` 服务直接通信。
- **规则持久化（[daemon/src/config.rs](../daemon/src/config.rs)）**：
  - 存储于 `C:\ProgramData\nnShaper\state.json`，写盘采用临时文件 `sync_all` + 原子替换（Windows 下先移除旧目标再 `rename`）。

### 4.2 ETW 实时逐应用采集与进程归因
- **ETW 内核网络事件订阅（[daemon/src/windows/monitor.rs](../daemon/src/windows/monitor.rs)）**：
  - 启动实时 ETW 会话 `nnShaperDaemonEtw`（64 KB 缓冲区、`FlushTimer = 1s`），通过 `EnableTraceEx2` 订阅 `Microsoft-Windows-Kernel-Network`（GUID `{7DD42A49-5329-4832-8DFD-43D979153A88}`）的 IPv4（`0x10`）与 IPv6（`0x20`）关键字事件。
  - 回调函数 `etw_event_callback` 根据事件 ID / Opcode 区分出站发送（`10 | 26 | 42 | 58`）与入站接收（`11 | 27 | 43 | 59`），累加对应 `app_id` 的收发字节数与关联 PID（单应用最多保留 32 个 PID）。
  - **短命进程名称保留**：首次见到某个 PID 时，在锁外调用 `query_process_image(pid)` 并写入 `pid_cache`（上限 `4096`），确保即使进程在下一秒采样前已经退出，其流量仍能归并到真实应用名而非退化为 `pid:N`。
- **1 秒对齐采样**：
  - `spawn_interface_sampler` 每 `900ms` 调用 `ControlTraceW(EVENT_TRACE_CONTROL_FLUSH)` 刷新内核缓冲，再休眠 `100ms` 后调用 `GetBestRoute2`（以 `8.8.8.8` 探测主路由网卡索引）与 `GetIfTable2` 读取 64 位 `InOctets` / `OutOctets` 计算全局速率（排除回环与隧道接口回退），同步更新 60 秒历史序列并刷新受控应用活跃端口计数。
- **路径规范化与 PE 版本信息提取（[daemon/src/windows/process.rs](../daemon/src/windows/process.rs)）**：
  - 使用 `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)` + `QueryFullProcessImageNameW` 获取进程路径（兼容高权限与部分受保护进程）。
  - `normalize_app_id` 剥离 `\\?\` 长路径前缀、统一反斜杠 `\`、大写盘符；内部查找键 `app_id_key` 统一转为小写以适配 Windows 大小写不敏感文件系统。
  - 通过 `GetFileVersionInfoW` / `VerQueryValueW` 按内嵌语言表与常见代码页（`040904B0`、`040904E4`、`080404B0`）依次读取 `FileDescription` / `ProductName`（带 `2048` 项缓存），缺失时回退至文件名词干。

### 4.3 混合内核管控引擎：WFP 零首包断网 + WinDivert 定向限速
Windows 端采用**职责分离的双内核机制**——断网走 WFP（零首包泄漏、零用户态包拷贝），限速走 WinDivert（定向端口拦截 + 精细令牌桶整形）：

1. **WFP 动态会话断网（[daemon/src/windows/wfp.rs](../daemon/src/windows/wfp.rs)）**：
   - 通过 `FwpmEngineOpen0` 创建带 `FWPM_SESSION_FLAG_DYNAMIC` 标志的会话——服务正常退出或意外崩溃时，Windows 内核都会自动销毁该会话下的全部规则，绝无断网残留。
   - 调用 `FwpmGetAppIdFromFileName0` 获取目标 exe 的内核级 AppID，在 `FwpmTransactionBegin0` / `FwpmTransactionCommit0` 事务内为每个被断网应用添加 **4 层** `FWP_ACTION_BLOCK` 规则：
     - `FWPM_LAYER_ALE_AUTH_CONNECT_V4` / `V6`（出站建连）
     - `FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4` / `V6`（入站接受）
   - 因为判决发生在内核 ALE 授权层，**可以实现真正的首包同步阻断**（不存在旁路竞态窗口）；对离线或已删除的 exe 路径则打印告警并跳过，不中断其他规则事务。
2. **WinDivert 定向限速（[daemon/src/windows/shaper.rs](../daemon/src/windows/shaper.rs)、[daemon/src/windows/windivert.rs](../daemon/src/windows/windivert.rs)）**：
   - **轻量 `FLOW` 追踪 + 存量端口补扫**：常驻打开一个 `WINDIVERT_LAYER_FLOW`（`WINDIVERT_FLAG_SNIFF | WINDIVERT_FLAG_RECV_ONLY`）句柄实时接收 `FLOW_ESTABLISHED` / `FLOW_DELETED` 事件，仅对命中的受控应用维护本地 TCP/UDP 端口集合；规则激活或方向变更时调用 `GetExtendedTcpTable` / `GetExtendedUdpTable` 补扫存量连接端口，确保已建立的长连接立即受控。
   - **动态定向 `NETWORK` 过滤**：仅根据当前活跃受控端口拼装过滤表达式（例如 `(inbound and (tcp.DstPort == 54321 or ...)) or (outbound and (tcp.SrcPort == 54322 or ...))`）；**无受控端口时不打开 `NETWORK` 句柄**，未限速应用与空闲期完全零开销，也不干扰 VPN / 代理流量。
   - **零分配解析与 ACK 直通**：`parse_packet_local_port` 直接在原始字节切片上解析 IPv4/IPv6 与 TCP/UDP 头；纯 TCP 控制包或零负载空载包（ACK / SYN / FIN / RST）直接放行，避免单向限速时饿死反向流量控制。
   - **最小堆令牌桶 `PacerQueue`**：按 `(app_key_hash, outbound)` 维护独立虚拟时间令牌桶，突发容差 `40ms`（`BURST_ALLOWANCE_SECS`），最大排队延迟按包传输时间动态钳制在 `120–300ms`（超额直接丢包以平滑触发 TCP 拥塞控制，防止缓冲区膨胀）；队列上限 `2048` 包 / `4 MB`。打开 `NETWORK` 句柄期间调用 `timeBeginPeriod(1)` 提升系统定时器精度至 1ms。
   - **对齐限制与无损调速**：带宽范围与 macOS 保持一致（`1,000 B/s` – `262,500,000 B/s`）。仅修改限速值时原地更新 `PortThrottleMap`（不重建 WinDivert 句柄、不断连）；仅在规则集合或限速方向变化时关闭旧句柄重建。关闭或重建时严格遵循「标记 `closed` 唤醒 → `join()` Pacer 线程 → `WinDivertClose` → `timeEndPeriod(1)`」顺序，避免 `use-after-close`。
   - **二进制布局安全**：[windivert.rs](../daemon/src/windows/windivert.rs) 在编译期通过 `const _` 断言校验 `WinDivertDataFlow == 64`、`WinDivertAddress == 80`。

### 4.4 Tauri v2 桌面端、4K HiDPI 与独立悬浮胶囊条
- **三窗口与单轮询架构（[win-app/src-tauri/tauri.conf.json](../win-app/src-tauri/tauri.conf.json)、[win-app/src-tauri/src/lib.rs](../win-app/src-tauri/src/lib.rs)）**：
  - `popover`（`380 × 560`）：不透明（`transparent: false`）、系统阴影（`shadow: true`）+ Win11 `DWMWA_WINDOW_CORNER_PREFERENCE = DWMWCP_ROUND`，从而在 4K HiDPI 下完整保留 WebView2 ClearType 亚像素抗锯齿文字锐度。
  - `pill`（`80 × 36`）：独立桌面悬浮胶囊条（`title: ""`、`decorations: false`、`transparent: true`、`shadow: false`、`alwaysOnTop: true`、`skipTaskbar: true`），垂直双行排列（`↑` 上 / `↓` 下，空闲显示 `0.0 KB/s` 或 `0.0 Kb/s` 保持间距紧凑零留白），支持「低调单色灰」（`pill_muted`，默认关）与原生右键菜单（显示主面板 / 打开设置 / 隐藏悬浮条）。
  - `settings`（`500 × 675`）：中英切换、单位切换、噪声阈值、`HKCU\Software\Microsoft\Windows\CurrentVersion\Run` 开机自启、悬浮条子选项与 UAC 一键安装/卸载后台服务。
  - 后台仅运行 **1 个** 1 秒轮询线程，通过 `nnshaper:snapshot` 事件同时广播给三个窗口；应用图标由 `SHGetFileInfoW` 提取并转换为 PNG Base64 data URL 缓存（上限 `512` 项）。
- **Per-Monitor V2 HiDPI 与定位**：
  - [win-app/src-tauri/build.rs](../win-app/src-tauri/build.rs) 嵌入 `PerMonitorV2, PerMonitor` DPI 感知 manifest。
  - 每次打开主面板时通过 `pop.set_size(LogicalSize::new(380.0, 560.0))` 重置逻辑尺寸，并按目标显示器 `work_area()` 与 `scale_factor()` 夹紧定位，避免 1080p ↔ 4K RDP 分辨率切换时尺寸失真或遮挡任务栏。
- **Windows DWM / `tao` 疑难工程解法**：
  1. **无阴影透明圆角**：Win11 的 `DWMWCP_ROUND` 会强制附带大面积窗口阴影，而 `DWMNCRP_DISABLED` 在含 `WS_CAPTION` 样式的窗口上会退化为经典 Win98 标题栏。最终方案为保持 DWM 启用，对 `pill` 设置 `transparent: true` + `shadow: false` + `DWMWCP_DONOTROUND` + `WS_POPUP`，圆角与 1px 描边全部由 CSS（`border-radius: 8px` + RGBA 背景）平滑绘制。
  2. **`pill_wnd_proc` 窗口过程子类化**：由于 `tao 0.38.0` 内部 `apply_diff()` 会周期性重新写入 `WS_CAPTION` 且默认 `WM_NCACTIVATE` 会在全屏焦点切换时绘制 `"nnShaper Sp..."` 标题栏重影，`lib.rs` 通过 `GWLP_WNDPROC` 安装子类化钩子：吞掉 `WM_NCPAINT`（返回 `0`）、`WM_NCACTIVATE` 透传 `LPARAM(-1)`、`WM_STYLECHANGING` 永久剥离 `WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_BORDER | WS_DLGFRAME` 并强制 `WS_POPUP`。
  3. **确定性拖拽与边缘磁吸**：`tao` 的 `startDragging()` 通过 `PostMessageW(WM_NCLBUTTONDOWN, HTCAPTION)` 异步返回，若紧接着触发位置修正会竞态导致内部 `dragging` 标志永久锁死。现已改为前端 `setPointerCapture` 驱动 `begin_pill_drag` / `move_pill_drag` / `end_pill_drag`，底层调用 `GetCursorPos` + `SetWindowPos(SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE)`；松手时在 `work_area()` 内距边缘 `22 * scale` 自动磁吸到 `12 * scale` 边距并仅落盘一次坐标。
  4. **统一 Win32 可见性控制**：直接混用 `tao` 的 `window.hide()` 与 Win32 `ShowWindow(SW_SHOWNOACTIVATE)` 会使 `tao` 内部 `WindowFlags::VISIBLE` 缓存失步（导致第二次全屏无法隐藏）。因此所有悬浮条显隐判定与操作统一收口至 Win32 `IsWindowVisible` + `ShowWindowAsync(SW_SHOWNOACTIVATE / SW_HIDE)`。
- **事件驱动全屏自动隐藏（`< 20ms` 响应）**：
  - `system.rs` 的 `is_fullscreen_app_active(pill_hwnd)` 组合两路判定：① `SHQueryUserNotificationState()`（捕获独占 D3D 与演示模式 `QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE`）；② 前台窗口覆盖屏幕几何检查（补充 Chromium/Edge/Firefox HTML5 视频全屏与无边框游戏），显式排除桌面/任务栏类名（`Progman`、`WorkerW`、`Shell_TrayWnd`、`Shell_SecondaryTrayWnd`）、自身 PID、带 `WS_CAPTION` 的普通最大化窗口以及非悬浮条所在显示器的跨屏全屏窗口。
  - `lib.rs` 通过 `SetWinEventHook`（`WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS`）监听 `EVENT_SYSTEM_FOREGROUND` 与经过滤的 `EVENT_OBJECT_LOCATIONCHANGE`（仅放行 `OBJID_WINDOW && idChild == 0 && hwnd == GetForegroundWindow()`），实现几乎零空转开销的毫秒级显隐响应，并保留 1 秒快照轮询作为状态兜底。

### 4.5 Windows 10 / Windows 11 兼容性矩阵

| 特性 / 场景 | Windows 11 (x64) | Windows 10 (x64, 1809+/21H2/22H2) |
| --- | --- | --- |
| **ETW / WFP / WinDivert 核心能力** | ✅ 实测通过（Build 26300） | ✅ 均为标准内核 API（待实机回归测试） |
| **WebView2 Runtime** | ✅ 系统原生预装，离线即用 | ⚠️ 常规更新版已预装；LTSC/精简版离线机依赖 NSIS 默认在线引导 |
| **主弹窗（`popover`）边角** | ✅ `DWMWCP_ROUND` 原生圆角 | ℹ️ API 静默降级，呈 Win10 原生直角矩形（不崩溃） |
| **悬浮胶囊条（`pill`）** | ✅ 无阴影透明 CSS 圆角 | ✅ 基于 DirectComposition 与 CSS 绘制（待 Win10 DWM 实测） |
| **非底部任务栏定位** | ✅ 任务栏固定底部 | ⚠️ Win10 任务栏在顶部/左侧时，不遮挡任务栏但托盘弹窗默认仍贴右下角 |
| **字体渲染** | `Segoe UI Variable` / `Cascadia Mono` | 自动回退至 `Segoe UI` / `Microsoft YaHei UI` / `Consolas` |
| **ARM64（Windows on ARM）** | ❌ 不支持（仅打包 x64 `WinDivert64.sys`） | ❌ 不支持 |

---

## 5. 备选与已放弃技术方案对比

### 5.1 macOS 技术路线对比

| 方案 | 无需 $99 开发者账号 | 保持开启 SIP | 与 VPN/代理无感共存 | 按 App 监控精度 | 限速/断网能力 | 结论 |
| --- | --- | --- | --- | --- | --- | --- |
| **当前方案：`NetworkStatistics (ntstat)` + `libproc` + `pf`/`dummynet`（含 `nettop` 降级）** | **是** | **是** | **是** | 高（进程/Bundle/`EPID` 归并） | 原生内核级 TCP/UDP 限速与断网 | **采用** |
| Apple `NetworkExtension`（`NETransparentProxyProvider` / `NEFilterDataProvider`） | 否（需付费账号与特殊 Entitlement） | 需开发签名或关闭 SIP | 较好（系统层顺序拦截） | 极高（直接携带 audit token） | 极强（流级控制） | 放弃 |
| 内核扩展 `kext` / `DYLD_INSERT_LIBRARIES` 注入 | 是 | **否**（`kext` 废弃、注入被 SIP/Hardened Runtime 拦截） | 视实现而定 | 高 | 强 | 放弃 |
| 虚拟网卡 `utun` + 用户态协议栈（如 Go + gVisor `netstack`） | 是 | 是 | **否**（争夺默认路由 / 环回代理归因错乱） | 中（依赖外发五元组反查） | 强（用户态令牌桶） | 放弃 |
| 系统 HTTP/SOCKS5 代理链劫持 | 是 | 是 | **否**（覆盖用户系统代理） | 低（仅覆盖遵守代理环境变量的 App） | 仅限代理协议流量 | 放弃 |

#### 各已放弃方案详细评估

1. **Apple 官方 `NetworkExtension`（透明代理 / 内容过滤）**：
   - 通过 System Extension 注册 `NETransparentProxyProvider` 或 `NEFilterDataProvider`，由内核直接回调携带 `audit_token_t` 的数据流，是闭源商业软件（如 Little Snitch、LuLu 现代版）的标准方案。但系统扩展 Entitlements 严格绑定付费 Apple Developer Program 账号（$99/年）与审批，违背项目零付费账号与开源自编译约束。
2. **内核扩展（`kext`）与动态库注入（`DYLD_INSERT_LIBRARIES`）**：
   - 现代 macOS（尤其是 Apple Silicon）已废弃传统网络 `kext` 且加载需降低安全策略；`DYLD_INSERT_LIBRARIES` 会被 SIP 与 Hardened Runtime 直接剥离。
3. **虚拟网卡 `utun` + 用户态协议栈（Go + gVisor `netstack`）**：
   - 会与 Clash/Surge TUN、Tailscale、公司 VPN 争夺 `0.0.0.0/0` 或细分路由，且经本地 HTTP/SOCKS5 代理（`127.0.0.1:7890`）转发的流量在 `utun` 处进程归因全部变成代理软件自身；若要求用户改造成“单一前置 TUN + 上游代理”则破坏透明性。
4. **系统 HTTP/SOCKS5 代理劫持**：
   - 大量原生工具、游戏、下载器、QUIC/HTTP3 与自定义 UDP 协议不遵守系统代理，且强行改写会破坏用户原有代理配置。

### 5.2 Windows 技术路线对比

| 方案 | 零付费驱动签名证书 | 兼容 Secure Boot / HVCI | 与 VPN/代理无感共存 | 按 App 监控与断网精度 | 限速性能开销 | 结论 |
| --- | --- | --- | --- | --- | --- | --- |
| **当前方案：ETW + WFP + WinDivert（`FLOW` + 定向 `NETWORK`）** | **是**（复用 WHQL 签名 `WinDivert64.sys`） | **是** | **是**（无虚拟网卡） | 极高（WFP 同步零首包断网） | 低（仅拦截受控端口） | **采用** |
| 自研 WFP Callout 内核驱动 | 否（需付费 EV 证书与微软 HLK/WHQL 认证） | 是（通过认证后） | 是 | 极高 | 最低（全内核态） | 放弃 |
| Wintun 虚拟网卡 + 用户态协议栈 | 是 | 是 | **否**（争夺路由 / 代理归因失真） | 中（依赖端口反查） | 较高（全局流量拷贝） | 放弃 |
| 全局 `WinDivert("true")` 拦截 | 是 | 是 | 较好 | 较高 | 高（无规则流量也经用户态往返） | 放弃 |

- **自研 WFP Callout 驱动**：虽然理论上全内核态开销最低，但自签名驱动在默认 Win10/11（开启 Secure Boot 与 HVCI）上无法加载，而 EV 代码签名证书与微软 HLK/WHQL 认证成本高昂，违背“零付费证书 + 开源可复现构建”的核心约束。
- **Wintun + 用户态协议栈**：与 macOS `utun` 面临完全相同的路由冲突与代理归因失真问题。
- **全局 `WinDivert("true")`**：全系统每包都会穿越内核到用户态再注入回内核，吞吐下降且 CPU 开销显著；改用 `FLOW` 事件发现 + 按活跃端口动态拼接定向 `NETWORK` 过滤后，未受控应用保持零开销。

---

## 6. 当前已知限制与后续演进方向

### 6.1 macOS 端
1. **旁路异步拦截与「首包无法 100% 阻断」的架构边界**：虽然守护进程已由早期 250ms 轮询升级为 `NetworkStatistics` 事件驱动（前沿令牌桶首两次突发 0ms 响应 + 20ms 合并 + 25ms 未绑定端口快探），将新连接发现延迟压缩至毫秒级，但仍属于旁路获取本地端口后再异步调用 `pfctl` 下发规则，无法像 `NEFilterDataProvider` 那样在内核发包前同步阻塞判决首包。因此对于被 `block` 的应用，新建短连接的首个数据包（如 TCP `SYN`、单次短 UDP/DNS 请求或极短命进程的小包传输）可能在规则生效前的毫秒级窗口内已经发出，随后报文才会被拦截切断；`nnShaper` 定位为日常带宽整形与常规断网工具，不替代零首包防泄漏型安全防火墙。
2. **本地回环代理（`127.0.0.1`）场景的局限**：macOS 默认 `/etc/pf.conf` 含有 `set skip on lo0`，导致访问 `127.0.0.1:<port>` 本地代理的流量默认绕过 `pf` 锚点，且在全局流经本地代理端口时 `nettop` 也会体现代理进程本身的转发吞吐。后续计划调研轻量级透明回环协同机制补全代理后归因与整形。
3. **后续功能演进**：规则持久化（`state.json`）、离线应用预设与免 `sudo` CLI（`nnshaper`）已完成；后续可继续演进独立 Dashboard 历史报表、CLI `watch` 实时终端监控、规则导入导出以及 zsh 自动补全脚本。
4. **Swift 6 并发告警清理**：[AppStore.swift](../app/Sources/nnShaper/AppStore.swift) 在 `workerQueue.async` 闭包中访问 `@MainActor` 隔离的 `daemonClient` / `localMonitor` 存在非致命编译告警，后续可通过捕获局部变量并标记 `@unchecked Sendable`（两者内部均已使用 `NSLock` 保护）消除告警。

### 6.2 Windows 端
1. **仅支持 x64 架构**：当前打包的 `nnshaperd.exe` 与 `WinDivert64.sys` 均为 `x64`，暂不支持 Windows on ARM64 设备。
2. **Windows 10 实机回归与交互细节**：
   - 待在 Windows 10 22H2 x64 实机上完整验证安装、透明 `pill` DWM 渲染、全屏隐藏与 WFP/WinDivert 限速；并待在真 4K 显示器上确认 HiDPI 字体锐度。
   - **非底部任务栏托盘就近弹出**：后续可根据 `TrayIconEvent::Click` 坐标与 `work_area()` 相对 `monitor` 的位置判断任务栏方位，优化 Win10 顶部/左侧任务栏的弹窗贴靠位置。
   - **Settings 窗口深色标题栏**：后续为 `settings` 窗口补充 `DWMWA_USE_IMMERSIVE_DARK_MODE`（兼容 Win10 1809–1909 属性 `19` 与 Win10 20H1+/Win11 属性 `20`）。
3. **本地化、归并与 CLI**：托盘菜单项当前为静态英文，后续可同步 `i18n` 中英切换；UWP/MSIX 应用（如 `ApplicationFrameHost` / 商店包）的精细化归并及 Windows 端 CLI 客户端按需规划。
4. **本地回环代理与离线 WebView2**：与 macOS 类似，经 `127.0.0.1` 本地代理中转的流量在网络层归因时会体现为代理进程吞吐；若需覆盖完全离线的精简版 Win10 环境，后续可评估内置离线 WebView2 安装器或提供引导提示。
