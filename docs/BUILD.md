# 编译与打包指南

## 环境要求

- **macOS 13+**（当前打包目标：`arm64`）
- **Xcode Command Line Tools**（`swift`、`clang`、`codesign`、`SetFile`、`hdiutil`）
- **Rust**（`cargo`）+ **Python 3**（标准库生成 DMG `.DS_Store`）

## 常用命令

| 命令 | 说明 |
| :--- | :--- |
| `make bundle` | 编译 `nnshaperd` + `nnshaper` + `nnShaper`，组装并签名输出 `build/nnShaper.app` |
| `make dmg` | 打包 `build/nnShaper-v<version>-arm64.dmg` 与 `.sha256`（含背景、卷标与 `.DS_Store`） |
| `make test` | 运行守护进程与 CLI 单元测试（`cargo test`） |
| `make install-daemon` | 安装 `/usr/local/bin/nnshaperd` 与 `/usr/local/bin/nnshaper` 并启动系统 `LaunchDaemon`（需 `sudo`，保留已有规则） |
| `make uninstall-daemon` | 卸载服务、清理 `/usr/local/bin/nnshaper`、`com.apple/nnshaper` 锚点及规则文件（需 `sudo`） |
| `make icon` | 从 `assets/AppIcon.png` 重新生成 `assets/AppIcon.icns` |
| `make clean` | 清理 `daemon/target`、`app/.build` 与 `build/` |

## 本地开发

```zsh
# 编译并运行（仅前端改动）
make bundle && killall nnShaper 2>/dev/null; open build/nnShaper.app

# 修改了 daemon/ 后的重装与重启
sudo make install-daemon && killall nnShaper 2>/dev/null; open build/nnShaper.app

# 无 root / 无 PF 调试（--no-pf 默认不写系统目录；可加 --state 指定临时文件）
./daemon/target/release/nnshaperd --no-pf --socket /tmp/nnshaper.sock --state /tmp/state.json
./daemon/target/release/nnshaper --socket /tmp/nnshaper.sock status
```

## 发版打包与校验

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
