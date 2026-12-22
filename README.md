<p align="center">
  <img src="assets/AppIcon.png" width="96" height="96" alt="nnShaper icon" />
</p>

<h1 align="center">nnShaper</h1>

<p align="center">
  <img src="https://img.shields.io/badge/macOS-13%2B%20Apple%20Silicon-0EA5E9?style=flat-square&logo=apple&logoColor=white" alt="macOS 13+ Apple Silicon" />
  <img src="https://img.shields.io/badge/Windows-10%2F11%20x64-0078D4?style=flat-square&logo=windows&logoColor=white" alt="Windows 10/11 x64" />
  <img src="https://img.shields.io/badge/Built%20with-SwiftUI%20%2F%20Tauri%20%2B%20Rust-3B82F6?style=flat-square" alt="Built with SwiftUI / Tauri + Rust" />
  <a href="https://github.com/nachr-x/nnshaper/releases/latest"><img src="https://img.shields.io/badge/Release-v0.1.0-D946EF?style=flat-square" alt="Release v0.1.0" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-GPL--3.0-10B981?style=flat-square" alt="License GPL-3.0" /></a>
</p>

<p align="center">
  <strong>English</strong> · <a href="README_CN.md">简体中文</a>
  &nbsp;&nbsp;|&nbsp;&nbsp;
  <a href="#install">Quick Start</a> ·
  <a href="#features">Features</a> ·
  <a href="#cli">CLI</a> ·
  <a href="docs/BUILD.md">Build Guide</a> ·
  <a href="docs/DESIGN.md">Design</a>
</p>

**Native Network Shaper for macOS & Windows** — A lightweight desktop live bandwidth monitor and per-app speed limiter & network blocker built with **SwiftUI / Tauri v2 + Rust**.

- **No weakened system security** — macOS keeps SIP enabled with no Network Extension approvals; Windows reuses WHQL-signed WinDivert, compatible with Secure Boot and Memory Integrity (HVCI).
- **Friendly with VPNs & proxies** — runs alongside Clash/Surge (System Proxy & TUN), Tailscale, and corporate VPNs on both platforms without modifying system routing tables.

---

## Features

- **Live Speed Indicators**:
  - **macOS**: compact 2-line menu bar upload/download monitor with `MB/s` / `Mbps` switching, idle noise filtering, inactive-display dimming, and Light/Dark mode support.
  - **Windows**: system tray icon plus an optional standalone floating speed pill with edge snapping, muted monochrome gray mode, and event-driven fullscreen auto-hide.
- **Popover Overview**: 60-second dual-line traffic chart, `Active / Limited / Blocked` tabs, search filter, scrollable app list with hover sort-freeze, and panel pinning.
- **Per-App Limits & Blocking**: independent download/upload throttling via sliders or exact values (`1 KB/s`–`250 MB/s` / `2000 Mbps`), plus one-click **Block Network** (synchronous first-packet blocking via WFP on Windows).
- **Preset Rules**: click `+` to pick any app from `/Applications` (macOS) or browse for `.exe` files (Windows) and pre-configure limits or blocking before it goes online.
- **Persistence & Autostart**: rules persist across restarts; optional **Launch at Login** in Settings.
- **Command-Line Tool (`nnshaper`, macOS)**: control traffic and query status without `sudo`, with smart app-name matching and script-friendly `--json` / `-q` output.

> **Note**: On macOS, `nnShaper` uses sideband enforcement and is designed for everyday bandwidth shaping and blocking rather than zero-leak security firewalling—newly opened ultra-short connections may send an initial packet before blocking takes effect. On Windows, blocking is enforced synchronously at the kernel ALE layer via WFP. See [docs/DESIGN.md](docs/DESIGN.md) for details.

---

## Install

### macOS

1. Download `nnShaper-v*-arm64.dmg` (Apple Silicon, macOS 13+), open it, and drag `nnShaper.app` into `/Applications`.
2. **First-launch Gatekeeper step** (unsigned open-source build):
   ```zsh
   xattr -cr /Applications/nnShaper.app
   ```
   *(Or open the app once, dismiss the warning, then go to **System Settings → Privacy & Security → Open Anyway**.)*
3. Launch `nnShaper.app` — live monitoring starts immediately without root privileges.
4. Click **Monitor Only · Enable Shaper** (or **Settings → Install & Start Daemon**) and enter your password once to enable per-app throttling and blocking.

### Windows

1. Download and run `nnShaper_*_x64-setup.exe` (Windows 10 1809+ / Windows 11 x64), or build from source using [scripts/build-windows.ps1](scripts/build-windows.ps1).
2. Launch `nnShaper` — global live speed monitoring works immediately in the tray and floating speed pill without administrator privileges.
3. Click **Monitor Only · Enable Shaper** (or **Settings → Install & Start Service**) and approve the UAC prompt once to install the `nnshaperd` background service and enable per-app monitoring, throttling, and blocking.
4. *Note: Stripped or older Windows 10 builds without Edge WebView2 Runtime pre-installed require an internet connection during setup to bootstrap WebView2.*

---

## CLI

*Currently available on macOS.* Installing the daemon (via **Settings** or `sudo make install-daemon`) also installs the `nnshaper` command, which runs **without `sudo`**:

```zsh
# Status, live traffic, and active rules
nnshaper status
nnshaper list --active             # alias: ls; flags: --active | --limited | --blocked | --all
nnshaper rules
nnshaper list --active --unit bits --json

# Throttle, block, and clear per-app rules
nnshaper limit "Google Chrome" --down 2MB --up 500KB
nnshaper limit chrome --down 10Mbps  # single direction preserves the other
nnshaper limit chrome --down 0       # clear download limit only (also: none/off/unlimited)
nnshaper limit curl --down 1MB       # CLI tools in $PATH are auto-detected
nnshaper unlimit chrome              # clear limits, keep blocked state
nnshaper block DoubaoIme             # preserve existing speed limits
nnshaper unblock DoubaoIme           # restore previous speed limits
nnshaper clear chrome                # remove all rules for an app

# Global controls & scripting
nnshaper disable                     # alias: off (rules preserved)
nnshaper enable                      # alias: on
nnshaper reset                       # clear all rules
nnshaper -q limit chrome --down 2MB  # suppress stdout confirmation
```

- **Rate units**: `B`/`KB`/`MB`/`GB` (and `/s`, `K`/`M`/`G`) use 1024-based Bytes/s; `bps`/`Kbps`/`Mbps`/`Gbps` and `Kb`/`Mb`/`Gb` use 1000-based bits/s (`1 KB/s`–`250 MB/s` / `8 Kbps`–`2.1 Gbps`).
- **Target matching**: matches app names (exact or unique substring), `$PATH` tools, or full `.app`/executable paths; use `--bin <name>` only for custom binaries outside `$PATH`.
- Run `nnshaper --help` for full usage.

---

## Uninstall

### macOS

1. **Recommended**: Open `nnShaper` **Settings**, turn off **Launch at Login**, and click **Uninstall** to stop the background service and remove saved rules. Then quit (`⌘Q`) and move `/Applications/nnShaper.app` to Trash.
2. **If you deleted `nnShaper.app` first**, run this cleanup command in Terminal:
   ```zsh
   sudo launchctl bootout system/dev.nachr.nnshaperd 2>/dev/null; sudo pfctl -a com.apple/nnshaper -F all 2>/dev/null; sudo rm -rf /Library/LaunchDaemons/dev.nachr.nnshaperd.plist /usr/local/bin/nnshaperd /usr/local/bin/nnshaper /var/run/nnshaper.sock /var/log/nnshaperd.log "/Library/Application Support/nnShaper"; rm -f ~/Library/LaunchAgents/dev.nachr.nnshaper.plist
   ```

### Windows

1. **Recommended**: Open `nnShaper` **Settings**, turn off **Launch at Login**, and click **Uninstall** to stop and remove the `nnshaperd` service. Then quit from the tray and uninstall `nnShaper` in Windows **Settings → Apps**.
2. **If you uninstalled the app first**, run this cleanup command in an elevated PowerShell:
   ```powershell
   sc.exe stop nnshaperd; sc.exe delete nnshaperd; Remove-Item -Recurse -Force C:\ProgramData\nnShaper
   ```

---

## Documentation

- **Architecture, Internals & Known Limitations**: [docs/DESIGN.md](docs/DESIGN.md)
- **Build, Test & Packaging**: [docs/BUILD.md](docs/BUILD.md)

---

## License

Licensed under the [GNU General Public License v3.0](LICENSE).
