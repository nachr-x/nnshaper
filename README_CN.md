<p align="center">
  <img src="assets/AppIcon.png" width="96" height="96" alt="nnShaper icon" />
</p>

<h1 align="center">nnShaper</h1>

<p align="center">
  <img src="https://img.shields.io/badge/macOS-13%2B%20Apple%20Silicon-0EA5E9?style=flat-square&logo=apple&logoColor=white" alt="macOS 13+ Apple Silicon" />
  <img src="https://img.shields.io/badge/技术栈-SwiftUI%20%2B%20Rust-3B82F6?style=flat-square" alt="SwiftUI + Rust" />
  <img src="https://img.shields.io/badge/内核引擎-pf%20%2B%20dummynet-8B5CF6?style=flat-square" alt="pf + dummynet" />
  <a href="https://github.com/nachr-x/nnshaper/releases/latest"><img src="https://img.shields.io/badge/版本-v0.1.0-D946EF?style=flat-square" alt="版本 v0.1.0" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/协议-GPL--3.0-10B981?style=flat-square" alt="协议 GPL-3.0" /></a>
</p>

<p align="center">
  <a href="README.md">English</a> · <strong>简体中文</strong>
  &nbsp;&nbsp;|&nbsp;&nbsp;
  <a href="#快速安装">快速安装</a> ·
  <a href="#主要功能">主要功能</a> ·
  <a href="#命令行工具-cli">命令行</a> ·
  <a href="docs/BUILD.md">编译打包</a> ·
  <a href="docs/DESIGN.md">架构设计</a>
</p>

**macOS 原生网络限速器** — 基于 **SwiftUI + Rust** 打造的菜单栏实时网速监控与单应用内核级限速/断网工具（`pf` + `dummynet`）。

- **无需关闭 SIP（系统完整性保护）**
- **零路由表冲突**：通过独立 `pf` 子锚点（`com.apple/nnshaper`）与 `dnctl` 管道限速，不创建冲突的 `utun` 路由，与 Clash / Surge（系统代理 & TUN）、Tailscale 及企业 VPN 无缝共存。

---

## 主要功能

- **菜单栏实时网速**：原生模板图标显示上传/下载速率，支持 `MB/s` 与 `Mbps` 切换、静默流量过滤、多屏失焦自动变灰与深浅色自适应。
- **磨砂弹出面板**：60 秒双线速率曲线、`活跃 / 已限速 / 已拦截` 分组筛选、搜索过滤、固定 7 行 LRU 防跳动列表与面板置顶（Pin）。
- **单应用精细限速与一键断网**：独立设置下载/上传限速（分段滑块 + 自定义精确数值输入，支持 `1 KB/s` 至 `250 MB/s` / `2000 Mbps`），或一键禁止应用联网。
- **预设任意应用规则**：点击 `+` 直接从 `/Applications` 挑选尚未联网的应用，提前配置限速或禁止联网规则。
- **规则持久化与开机自启**：限速/拦截规则自动保存至 `/Library/Application Support/nnShaper/state.json`，系统重启后自动恢复；支持通过用户级 `LaunchAgents` 配置开机自动启动。
- **命令行工具（`nnshaper`）**：随守护进程自动安装至 `/usr/local/bin/nnshaper`，无需 `sudo` 即可调用；支持应用名智能匹配、限速/断网控制、变更回显及 `--json` / `-q` 脚本输出。

---

## 架构概览

- **`daemon/`（`nnshaperd` + `nnshaper`，Rust + Darwin `libproc` C shim）**：
  - `nnshaperd`（特权守护进程）：使用 64 位 `IFMIB_IFDATA` 采集网卡总吞吐量（避免 32 位 4 GB 溢出），并通过 `nettop` 获取单进程流量增量。
  - 自动将子进程（如 Chrome / Electron Helper）归并到所属 `.app` 应用。
  - 动态将已限速/拦截应用的本地 TCP/UDP 端口绑定至 `com.apple/nnshaper` 内的 `dnctl` 管道或 `block drop quick` 规则。
  - 持久化规则状态，并通过 `/var/run/nnshaper.sock` 提供 JSON-RPC 接口。
  - `nnshaper`（命令行客户端）：免 `sudo` 连接 `/var/run/nnshaper.sock`，实时查看流量并管理规则。
- **`app/`（`nnShaper.app`，SwiftUI + AppKit）**：
  - 无需 root 权限即可开箱即用**仅监控模式**。
  - 设置页提供一键安装/卸载特权守护进程，启用内核级限速与断网控制。

---

## 快速安装

1. 下载 `nnShaper-v*-arm64.dmg`（Apple Silicon，macOS 13+），打开后将 `nnShaper.app` 拖入 `/Applications`。
2. **首次启动绕过 Gatekeeper**（未公证的开源应用）：
   ```zsh
   xattr -cr /Applications/nnShaper.app
   ```
   *（也可以先双击应用并关闭弹窗，然后前往 **系统设置 → 隐私与安全性 → 仍要打开**。）*
3. 打开 `nnShaper.app`，无需管理员权限即可立即监控实时网速。
4. 点击 **仅监控 · 启用限速引擎**（或 **设置 → 安装并启动守护进程**），输入一次管理员密码即可启用单应用限速与断网（无需关闭 SIP 或授权 Network Extension）。

---

## 命令行工具 (CLI)

安装守护进程（通过**设置页**或 `sudo make install-daemon`）时，会自动将 `nnshaper` 安装至 `/usr/local/bin/nnshaper`。通过 `/var/run/nnshaper.sock` 通信，日常使用**无需 `sudo`**。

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

- **速率单位**：`B`/`KB`/`MB`/`GB`（及 `/s`、`K`/`M`/`G`）按 1024 进制 Bytes/s 计算；`bps`/`Kbps`/`Mbps`/`Gbps` 与 `Kb`/`Mb`/`Gb` 按 1000 进制 bits/s 计算。范围限制：`1 KB/s`–`250 MB/s`（`8 Kbps`–`2.1 Gbps`）。
- **目标匹配**：支持应用名（精确或唯一子串）、`$PATH` 内的命令行工具名或完整 `.app`/可执行文件路径；命中多个候选时拒绝执行并列出候选。仅对不在 `$PATH` 中的自定义二进制才需使用 `--bin <name>`。
- 运行 `nnshaper --help` 查看完整参数（含 `--socket <path>`）。

---

## 卸载

1. **推荐方式**：在 `nnShaper` **设置** 中关闭开机自动启动并点击 **卸载**（停止后台 LaunchDaemon、清空 `com.apple/nnshaper` 锚点规则并删除 `/Library/Application Support/nnShaper/state.json`），随后退出（`⌘Q`）并将 `/Applications/nnShaper.app` 移入废纸篓。
2. **若已直接删除应用**：在终端执行以下命令清理后台服务、防火墙规则、状态文件与自启配置：
   ```zsh
   sudo launchctl bootout system/dev.nachr.nnshaperd 2>/dev/null; sudo pfctl -a com.apple/nnshaper -F all 2>/dev/null; sudo rm -rf /Library/LaunchDaemons/dev.nachr.nnshaperd.plist /usr/local/bin/nnshaperd /usr/local/bin/nnshaper /var/run/nnshaper.sock /var/log/nnshaperd.log "/Library/Application Support/nnShaper"; rm -f ~/Library/LaunchAgents/dev.nachr.nnshaper.plist
   ```

---

## 文档与源码编译

- **编译、测试与 DMG 打包**：请参阅 [docs/BUILD.md](docs/BUILD.md)。
- **架构与技术设计**：请参阅 [docs/DESIGN.md](docs/DESIGN.md)。

---

## 开源协议

基于 [GPL-3.0](LICENSE) 协议开源。
