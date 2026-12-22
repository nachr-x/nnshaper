<p align="center">
  <img src="assets/AppIcon.png" width="96" height="96" alt="nnShaper icon" />
</p>

<h1 align="center">nnShaper</h1>

<p align="center">
  <img src="https://img.shields.io/badge/macOS-13%2B%20Apple%20Silicon-0EA5E9?style=flat-square&logo=apple&logoColor=white" alt="macOS 13+ Apple Silicon" />
  <img src="https://img.shields.io/badge/Windows-10%2F11%20x64-0078D4?style=flat-square&logo=windows&logoColor=white" alt="Windows 10/11 x64" />
  <img src="https://img.shields.io/badge/技术栈-SwiftUI%20%2F%20Tauri%20%2B%20Rust-3B82F6?style=flat-square" alt="SwiftUI / Tauri + Rust" />
  <a href="https://github.com/nachr-x/nnshaper/releases/latest"><img src="https://img.shields.io/badge/版本-v0.1.0-D946EF?style=flat-square" alt="版本 v0.1.0" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/协议-GPL--3.0-10B981?style=flat-square" alt="协议 GPL-3.0" /></a>
</p>

<p align="center">
  <a href="README.md">English</a> · <strong>简体中文</strong>
  &nbsp;&nbsp;|&nbsp;&nbsp;
  <a href="#快速安装">快速安装</a> ·
  <a href="#主要功能">主要功能</a> ·
  <a href="#命令行工具">命令行</a> ·
  <a href="docs/BUILD.md">编译打包</a> ·
  <a href="docs/DESIGN.md">架构设计</a>
</p>

**macOS & Windows 原生网络限速器** — 基于 **SwiftUI / Tauri v2 + Rust** 打造的轻量桌面实时网速监控与单应用限速/断网工具。

- **不降低系统安全性** — macOS 保持 SIP 开启且无需授权 Network Extension；Windows 复用 WHQL 签名 WinDivert，兼容 Secure Boot 与内存完整性（HVCI）。
- **兼容 VPN 与代理** — 双端均不修改系统路由表，与 Clash / Surge（系统代理 & TUN）、Tailscale 及企业 VPN 无缝共存。

---

## 主要功能

- **实时网速指示器**：
  - **macOS**：双行等宽菜单栏上传/下载速率，支持 `MB/s` 与 `Mbps` 切换、静默流量过滤、多屏失焦变灰与深浅色自适应。
  - **Windows**：系统托盘图标 + 可开关的独立桌面悬浮网速胶囊条，支持边缘磁吸、低调单色灰与事件驱动全屏自动隐藏。
- **弹出总览面板**：60 秒双线速率曲线、`活跃 / 已限速 / 已拦截` 分组筛选、搜索过滤、支持滚动与悬停冻结排序的应用列表，以及面板置顶。
- **单应用限速与一键断网**：独立设置下载/上传限速（滑块 + 自定义精确输入，支持 `1 KB/s`–`250 MB/s` / `2000 Mbps`），或一键禁止应用联网（Windows 通过 WFP 支持首包同步阻断）。
- **预设应用规则**：点击 `+` 从 `/Applications`（macOS）或选择 `.exe`（Windows）挑选尚未联网的应用，提前配置限速或断网规则。
- **规则持久化与开机自启**：规则跨重启自动保留，可在设置页开启开机自动启动。
- **命令行工具（`nnshaper`，macOS）**：免 `sudo` 查看流量与管理规则，支持应用名智能匹配与 `--json` / `-q` 脚本输出。

> **说明**：macOS 端采用旁路规则机制，定位为日常带宽整形与常规断网工具（新建极短连接的首个数据包可能在规则生效前发出）；Windows 端由 WFP 在内核 ALE 层同步阻断首包。详见 [docs/DESIGN.md](docs/DESIGN.md)。

---

## 快速安装

### macOS

1. 下载 `nnShaper-v*-arm64.dmg`（Apple Silicon，macOS 13+），打开后将 `nnShaper.app` 拖入 `/Applications`。
2. **首次启动绕过 Gatekeeper**（未公证开源应用）：
   ```zsh
   xattr -cr /Applications/nnShaper.app
   ```
   *（也可以先双击应用并关闭弹窗，再前往 **系统设置 → 隐私与安全性 → 仍要打开**。）*
3. 打开 `nnShaper.app`，无需管理员权限即可立即监控实时网速。
4. 点击 **仅监控 · 启用限速引擎**（或 **设置 → 安装并启动守护进程**），输入一次管理员密码即可启用单应用限速与断网。

### Windows

1. 下载并运行 `nnShaper_*_x64-setup.exe`（Windows 10 1809+ / Windows 11 x64），或通过 [scripts/build-windows.ps1](scripts/build-windows.ps1) 从源码构建。
2. 启动 `nnShaper`，无需管理员权限即可在托盘与悬浮网速条查看全局实时网速。
3. 点击 **仅监控 · 启用限速引擎**（或 **设置 → 安装并启动后台服务**），同意一次 UAC 提权即可安装 `nnshaperd` 后台服务，启用逐应用监控、限速与断网。
4. *提示：未预装 Edge WebView2 Runtime 的精简版或老版本 Windows 10 安装时需联网自动下载 WebView2。*

---

## 命令行工具

*目前仅支持 macOS。* 安装守护进程（通过**设置页**或 `sudo make install-daemon`）时会自动安装 `nnshaper`，日常使用**无需 `sudo`**：

```zsh
# 查看状态、实时流量与当前规则
nnshaper status
nnshaper list --active             # 别名: ls；筛选: --active | --limited | --blocked | --all
nnshaper rules
nnshaper list --active --unit bits --json

# 单应用限速、断网与清除
nnshaper limit "Google Chrome" --down 2MB --up 500KB
nnshaper limit chrome --down 10Mbps  # 只改单向会保留另一方向原值
nnshaper limit chrome --down 0       # 仅清除下载限速（也支持 none/off/unlimited）
nnshaper limit curl --down 1MB       # 自动识别 $PATH 中的命令行工具
nnshaper unlimit chrome              # 仅清除限速，保留断网状态
nnshaper block DoubaoIme             # 拉黑并保留原有限速配置
nnshaper unblock DoubaoIme           # 解除拉黑并恢复原有限速
nnshaper clear chrome                # 清除该应用全部规则

# 全局开关与脚本友好输出
nnshaper disable                     # 别名: off（保留已有规则）
nnshaper enable                      # 别名: on
nnshaper reset                       # 清除全部规则
nnshaper -q limit chrome --down 2MB  # 静默模式（不输出确认信息）
```

- **速率单位**：`B`/`KB`/`MB`/`GB`（及 `/s`、`K`/`M`/`G`）按 1024 进制 Bytes/s 计算；`bps`/`Kbps`/`Mbps`/`Gbps` 与 `Kb`/`Mb`/`Gb` 按 1000 进制 bits/s 计算（`1 KB/s`–`250 MB/s` / `8 Kbps`–`2.1 Gbps`）。
- **目标匹配**：支持应用名（精确或唯一子串）、`$PATH` 内的命令行工具名或完整 `.app`/可执行文件路径；仅对不在 `$PATH` 中的自定义二进制才需使用 `--bin <name>`。
- 运行 `nnshaper --help` 查看完整参数。

---

## 卸载

### macOS

1. **推荐方式**：在 `nnShaper` **设置** 中关闭开机自动启动并点击 **卸载**（停止后台服务并清理已保存规则），随后退出（`⌘Q`）并将 `/Applications/nnShaper.app` 移入废纸篓。
2. **若已直接删除应用**：在终端执行以下命令清理后台服务与规则：
   ```zsh
   sudo launchctl bootout system/dev.nachr.nnshaperd 2>/dev/null; sudo pfctl -a com.apple/nnshaper -F all 2>/dev/null; sudo rm -rf /Library/LaunchDaemons/dev.nachr.nnshaperd.plist /usr/local/bin/nnshaperd /usr/local/bin/nnshaper /var/run/nnshaper.sock /var/log/nnshaperd.log "/Library/Application Support/nnShaper"; rm -f ~/Library/LaunchAgents/dev.nachr.nnshaper.plist
   ```

### Windows

1. **推荐方式**：在 `nnShaper` **设置** 中关闭开机自动启动并点击 **卸载**（停止并移除 `nnshaperd` 服务），退出托盘程序后在 Windows **设置 → 应用** 中卸载 `nnShaper`。
2. **若已先卸载应用**：以管理员身份打开 PowerShell 执行以下清理命令：
   ```powershell
   sc.exe stop nnshaperd; sc.exe delete nnshaperd; Remove-Item -Recurse -Force C:\ProgramData\nnShaper
   ```

---

## 文档与开发

- **架构设计、实现细节与已知限制**：[docs/DESIGN.md](docs/DESIGN.md)
- **编译、测试与打包**：[docs/BUILD.md](docs/BUILD.md)

---

## 开源协议

基于 [GPL-3.0](LICENSE) 协议开源。
