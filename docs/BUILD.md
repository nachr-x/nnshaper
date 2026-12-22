# 编译与打包指南

---

## macOS

### 环境要求

- **macOS 13+**（当前打包目标：`arm64`）
- **Xcode Command Line Tools**（`swift`、`clang`、`codesign`、`SetFile`、`hdiutil`）
- **Rust**（`cargo`）+ **Python 3**（标准库生成 DMG `.DS_Store`）

### 常用命令

| 命令 | 说明 |
| :--- | :--- |
| `make bundle` | 编译 `nnshaperd` + `nnshaper` + `nnShaper`，组装并签名输出 `build/nnShaper.app` |
| `make dmg` | 打包 `build/nnShaper-v<version>-arm64.dmg` 与 `.sha256`（含背景、卷标与 `.DS_Store`） |
| `make test` | 运行守护进程与 CLI 单元测试（`cargo test`） |
| `make install-daemon` | 安装 `/usr/local/bin/nnshaperd` 与 `/usr/local/bin/nnshaper` 并启动系统 `LaunchDaemon`（需 `sudo`，保留已有规则） |
| `make uninstall-daemon` | 卸载服务、清理 `/usr/local/bin/nnshaper`、`com.apple/nnshaper` 锚点及规则文件（需 `sudo`） |
| `make icon` | 从 `assets/AppIcon.png` 重新生成 `assets/AppIcon.icns` |
| `make clean` | 清理 `daemon/target`、`app/.build` 与 `build/` |

### 本地开发

```zsh
# 编译并运行（仅前端改动）
make bundle && killall nnShaper 2>/dev/null; open build/nnShaper.app

# 修改了 daemon/ 后的重装与重启
sudo make install-daemon && killall nnShaper 2>/dev/null; open build/nnShaper.app

# 无 root / 无 PF 调试（--no-pf 默认不写系统目录；可加 --state 指定临时文件）
./daemon/target/release/nnshaperd --no-pf --socket /tmp/nnshaper.sock --state /tmp/state.json
./daemon/target/release/nnshaper --socket /tmp/nnshaper.sock status
```

### 发版打包与校验

- **版本号**：优先取环境变量 `VERSION`，默认读取 `daemon/Cargo.toml`。
- **签名**：`bundle-app.sh` 按 `nnshaperd` / `nnshaper` → `nnShaper` → `nnShaper.app` 由内向外 ad-hoc 签名。

```zsh
# 指定版本打包 / 跳过 Finder 样式化
VERSION=0.2.0 make dmg
SKIP_DMG_STYLE=1 make dmg

# 校验签名与 DMG 完整性
codesign --verify --deep --strict build/nnShaper.app
(cd build && shasum -a 256 -c nnShaper-v0.1.0-arm64.dmg.sha256)

# 推出旧卷后打开验证 DMG 窗口
hdiutil detach /Volumes/nnShaper -quiet 2>/dev/null || true
open build/nnShaper-v0.1.0-arm64.dmg
```

---

## Windows (x64)

### 环境要求

- **Windows 10（1809+） / Windows 11（x64）**
- **Rust**（`x86_64-pc-windows-msvc` 工具链，通过 `rustup` 安装）
- **Node.js LTS**（脚本使用 `npm.cmd`）
- **Visual Studio 2022 Build Tools**（勾选「使用 C++ 的桌面开发」与 Windows 10/11 SDK）
- **Microsoft Edge WebView2 Runtime**（Windows 11 已预装；NSIS 打包工具会由 Tauri 首次构建时自动下载）
- **WinDivert 2.2.2-A SDK**：无需手动配置——`build-windows.ps1` 会自动下载并校验 SHA-256，缓存至 `build\deps\WinDivert-2.2.2-A\x64`（离线环境可通过 `-WinDivertDir` 或 `$env:WINDIVERT_DIR` 指定）

### 常用命令（PowerShell）

| 命令 | 说明 |
| :--- | :--- |
| `.\scripts\build-windows.ps1` | 自动准备 WinDivert、编译 `nnshaperd.exe` 与 `nnshaper-win.exe`、打包 NSIS 安装器并复制到 `build\`（附 `.sha256`） |
| `.\scripts\build-windows.ps1 -NoBundle` | 仅编译便携 `nnshaper-win.exe` 与 `nnshaperd.exe`，跳过 NSIS 打包 |
| `.\scripts\build-windows.ps1 -WinDivertDir <path>` | 使用本地已解压的 WinDivert 目录（支持根目录或 `x64` 子目录），跳过自动下载 |
| `.\scripts\build-windows.ps1 -SkipDownload` | 禁用联网下载（仅使用 `-WinDivertDir`、`WINDIVERT_DIR` 或本地 `build\deps` 缓存） |
| `.\scripts\build-windows.ps1 -Clean` | 构建前清理 `resources\daemon`、`win-app\dist` 与旧的 `build\nnShaper_*_x64-setup.exe*`（保留 `build\deps` 缓存） |
| `cd daemon; cargo test` | 运行守护进程单元测试（需已设置 `WINDIVERT_DIR` 或已执行一次构建脚本缓存 WinDivert） |

### 本地开发与调试

```powershell
# 首次构建（自动下载并校验 WinDivert 2.2.2-A）
.\scripts\build-windows.ps1

# 无提权 / 无内核拦截前台调试守护进程（--no-shaper 跳过 WFP/WinDivert）
.\daemon\target\release\nnshaperd.exe --console --no-shaper --state .\build\dev-state.json

# 手动安装 / 卸载后台服务（需管理员 PowerShell）
.\daemon\target\release\nnshaperd.exe --install-service
.\daemon\target\release\nnshaperd.exe --uninstall-service

# 启动 Tauri 前端开发模式（热重载）
cd win-app
npm.cmd run tauri -- dev
```

### 发版打包与校验

- **版本号同步**：发版前同步更新以下三处版本号：
  - `daemon/Cargo.toml`
  - `win-app/src-tauri/Cargo.toml`
  - `win-app/src-tauri/tauri.conf.json`
- **产物位置**：
  - 安装包：`build\nnShaper_<version>_x64-setup.exe` 与 `build\nnShaper_<version>_x64-setup.exe.sha256`
  - 便携程序：`win-app\src-tauri\target\release\nnshaper-win.exe`（需搭配服务运行）

```powershell
# 校验安装包 SHA-256
$expected = (Get-Content build\nnShaper_0.1.0_x64-setup.exe.sha256).Split(' ')[0]
$actual = (Get-FileHash build\nnShaper_0.1.0_x64-setup.exe -Algorithm SHA256).Hash.ToLower()
if ($expected -eq $actual) { "SHA-256 OK: $actual" } else { throw "Mismatch: $actual != $expected" }
```

---

## 双平台一键打包（macOS + Windows）

在 macOS 上可通过 [scripts/package-all.sh](../scripts/package-all.sh) **并行**执行本机 macOS DMG 打包与远程 SSH Windows NSIS 打包，自动拉回 Windows 安装包并在本地统一校验双端 SHA-256。

```zsh
# 一键并行打包（产物统一输出至 build/）
./scripts/package-all.sh --win-host <windows-ssh-host> --win-dir nnshaper-build

# 或通过环境变量传入主机名
WIN_BUILD_HOST=<windows-ssh-host> ./scripts/package-all.sh
```

| 参数 / 环境变量 | 说明 |
| :--- | :--- |
| `--win-host` / `WIN_BUILD_HOST` | 远程 Windows 构建机 SSH 主机名（需已配置免密登录） |
| `--win-dir` / `WIN_BUILD_DIR` | 远程构建目录（默认 `nnshaper-build`，位于远程用户主目录下，支持绝对路径） |
| `--win-divert-dir` / `WIN_DIVERT_DIR` | 透传给 Windows 端 `-WinDivertDir`（离线环境指定本地 WinDivert SDK） |
| `--version` / `VERSION` | 覆盖 macOS 打包版本号（若与 Windows 端不一致会输出告警） |
| `--mac-only` / `--win-only` | 仅打包单端 |
| `--sequential` | 串行执行双端构建（默认并行） |
| `--clean` | 打包前清理旧的安装包产物（保留依赖与编译缓存） |
| `--skip-dmg-style` | 跳过 macOS DMG Finder 样式化 |

**统一输出产物（`build/`）**：
- `build/nnShaper-v<version>-arm64.dmg` + `.sha256`
- `build/nnShaper_<version>_x64-setup.exe` + `.sha256`
