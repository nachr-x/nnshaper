<p align="center">
  <img src="assets/AppIcon.png" width="96" height="96" alt="nnShaper icon" />
</p>

<h1 align="center">nnShaper</h1>

<p align="center">
  <img src="https://img.shields.io/badge/macOS-13%2B%20Apple%20Silicon-0EA5E9?style=flat-square&logo=apple&logoColor=white" alt="macOS 13+ Apple Silicon" />
  <img src="https://img.shields.io/badge/Built%20with-SwiftUI%20%2B%20Rust-3B82F6?style=flat-square" alt="Built with SwiftUI + Rust" />
  <img src="https://img.shields.io/badge/Engine-pf%20%2B%20dummynet-8B5CF6?style=flat-square" alt="Engine pf + dummynet" />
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

**Native Network Shaper for macOS** — A lightweight menu bar live bandwidth monitor and per-app speed limiter & network blocker built with **SwiftUI + Rust**.

- **Works with SIP enabled** — no system integrity changes or Network Extension approvals required.
- **Friendly with VPNs & proxies** — runs alongside Clash/Surge (System Proxy & TUN), Tailscale, and corporate VPNs without modifying system routing tables.

---

## Features

- **Menu Bar Live Speeds**: compact 2-line upload/download monitor with `MB/s` / `Mbps` switching, idle noise filtering, inactive-display dimming, and Light/Dark mode support.
- **Popover Overview**: 60-second dual-line traffic chart, `Active / Limited / Blocked` tabs, search filter, scrollable app list with hover sort-freeze, and panel pinning.
- **Per-App Limits & Blocking**: independent download/upload throttling via sliders or exact values (`1 KB/s`–`250 MB/s` / `2000 Mbps`), plus one-click **Block Network**.
- **Preset Rules**: click `+` to pick any app from `/Applications` and pre-configure limits or blocking before it goes online.
- **Persistence & Autostart**: rules persist across restarts; optional **Launch at Login** in Settings.
- **Command-Line Tool (`nnshaper`)**: control traffic and query status without `sudo`, with smart app-name matching and script-friendly `--json` / `-q` output.

> **Note**: `nnShaper` is designed for everyday bandwidth shaping and blocking rather than zero-leak security firewalling—newly opened ultra-short connections may send an initial packet before blocking takes effect. See [docs/DESIGN.md](docs/DESIGN.md) for details.

---

## Install

1. Download `nnShaper-v*-arm64.dmg` (Apple Silicon, macOS 13+), open it, and drag `nnShaper.app` into `/Applications`.
2. **First-launch Gatekeeper step** (unsigned open-source build):
   ```zsh
   xattr -cr /Applications/nnShaper.app
   ```
   *(Or open the app once, dismiss the warning, then go to **System Settings → Privacy & Security → Open Anyway**.)*
3. Launch `nnShaper.app` — live monitoring starts immediately without root privileges.
4. Click **Monitor Only · Enable Shaper** (or **Settings → Install & Start Daemon**) and enter your password once to enable per-app throttling and blocking.

---

## CLI

Installing the daemon (via **Settings** or `sudo make install-daemon`) also installs the `nnshaper` command, which runs **without `sudo`**:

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

1. **Recommended**: Open `nnShaper` **Settings**, turn off **Launch at Login**, and click **Uninstall** to stop the background service and remove saved rules. Then quit (`⌘Q`) and move `/Applications/nnShaper.app` to Trash.
2. **If you deleted `nnShaper.app` first**, run this cleanup command in Terminal:
   ```zsh
   sudo launchctl bootout system/dev.nachr.nnshaperd 2>/dev/null; sudo pfctl -a com.apple/nnshaper -F all 2>/dev/null; sudo rm -rf /Library/LaunchDaemons/dev.nachr.nnshaperd.plist /usr/local/bin/nnshaperd /usr/local/bin/nnshaper /var/run/nnshaper.sock /var/log/nnshaperd.log "/Library/Application Support/nnShaper"; rm -f ~/Library/LaunchAgents/dev.nachr.nnshaper.plist
   ```

---

## Documentation

- **Architecture, Internals & Known Limitations**: [docs/DESIGN.md](docs/DESIGN.md)
- **Build, Test & DMG Packaging**: [docs/BUILD.md](docs/BUILD.md)

---

## License

Licensed under the [GNU General Public License v3.0](LICENSE).
