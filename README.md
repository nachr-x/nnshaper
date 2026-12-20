<p align="center">
  <img src="assets/AppIcon.png" width="96" height="96" alt="nnShaper icon" />
</p>

<h1 align="center">nnShaper</h1>

<p align="center">
  <img src="https://img.shields.io/badge/macOS-13%2B%20Apple%20Silicon-0EA5E9?style=flat-square&logo=apple&logoColor=white" alt="macOS 13+ Apple Silicon" />
  <img src="https://img.shields.io/badge/Built%20with-SwiftUI%20%2B%20Rust-3B82F6?style=flat-square" alt="Built with SwiftUI + Rust" />
  <img src="https://img.shields.io/badge/Engine-pf%20%2B%20dummynet-8B5CF6?style=flat-square" alt="Engine pf + dummynet" />
  <a href="https://github.com/nachr-x/nnshaper/releases/latest"><img src="https://img.shields.io/badge/Release-v0.1.0-D946EF?style=flat-square" alt="Release v0.1.0" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-10B981?style=flat-square" alt="License MIT" /></a>
</p>

<p align="center">
  <strong>English</strong> · <a href="README_CN.md">简体中文</a>
  &nbsp;&nbsp;|&nbsp;&nbsp;
  <a href="#install-dmg">Quick Start</a> ·
  <a href="#features">Features</a> ·
  <a href="docs/BUILD.md">Build Guide</a> ·
  <a href="docs/DESIGN.md">Design</a>
</p>

**Native Network Shaper for macOS** — Menu bar live bandwidth monitor & per-app kernel traffic shaper (`pf` + `dummynet`), built with **SwiftUI + Rust**.

- **Works with SIP enabled**
- **Zero route table conflicts**: coexists seamlessly with Clash/Surge (System Proxy & TUN), Tailscale, and corporate VPNs by shaping traffic via an isolated `pf` sub-anchor (`com.apple/nnshaper`) and `dnctl` pipes rather than creating competing `utun` routes.

---

## Features

- **Native Menu Bar Monitor**: template-rendered 2-line upload/download speeds with `MB/s` / `Mbps` switching, idle noise filter, automatic inactive-display dimming, and Light/Dark mode adaptation.
- **Translucent Popover Panel**: 60-second dual-line sparkline, `Active / Limited / Blocked` tabs, search filter, fixed 7-row LRU list to prevent jumping, and panel pinning.
- **Per-App Throttling & Blocking**: independent download/upload limits via piecewise sliders and exact custom input (`1 KB/s` up to `250 MB/s` / `2000 Mbps`), plus one-click `Block Network`.
- **Preset App Rules**: click `+` to pick any app from `/Applications` and pre-configure limits or blocking before it sends traffic.
- **Rule Persistence & Launch at Login**: rules persist in `/Library/Application Support/nnShaper/state.json` across restarts; optional user-level `LaunchAgents` autostart.

---

## Architecture

- **`daemon/` (`nnshaperd`, Rust + Darwin `libproc` C shim)**:
  - Collects global interface throughput via 64-bit `IFMIB_IFDATA` counters (avoiding 32-bit 4 GB wrap-around) and per-PID network deltas via `nettop`.
  - Merges nested helper subprocesses (e.g., Chrome/Electron helpers) into their parent `.app` bundle.
  - Dynamically binds local TCP/UDP ports of throttled/blocked apps to `dnctl` pipes or `block drop quick` rules inside `com.apple/nnshaper`.
  - Persists rules and exposes a JSON-RPC Unix Domain Socket at `/var/run/nnshaper.sock`.
- **`app/` (`nnShaper.app`, SwiftUI + AppKit)**:
  - Works out of the box in **Monitor Only** mode without root privileges.
  - Offers one-click LaunchDaemon install/uninstall from **Settings** to enable kernel-level throttling and blocking.

---

## Install (DMG)

1. Download `nnShaper-v*-arm64.dmg` (Apple Silicon, macOS 13+), open it, and drag `nnShaper.app` into `/Applications`.
2. **First-launch Gatekeeper bypass** (because `nnShaper` is an open-source app without a paid Apple Developer ID / notarization):
   ```zsh
   xattr -cr /Applications/nnShaper.app
   ```
   *(Alternatively: double-click the app, dismiss the warning, then open **System Settings → Privacy & Security → Open Anyway**.)*
3. Open `nnShaper.app` — live monitoring starts immediately without root privileges.
4. Click **Monitor Only · Enable Shaper** (or **Settings → Install & Start Daemon**) and enter your administrator password once to enable per-app throttling and blocking (no SIP disable or Network Extension approval required).

---

## Uninstall

1. **Recommended**: Open `nnShaper` **Settings**, disable **Launch at Login**, and click **Uninstall** to stop the background LaunchDaemon, flush `com.apple/nnshaper` rules, and remove `/Library/Application Support/nnShaper/state.json`. Then quit (`⌘Q`) and move `/Applications/nnShaper.app` to Trash.
2. **If you deleted `nnShaper.app` first**, run this cleanup command in Terminal so background rules do not keep running:
   ```zsh
   sudo launchctl bootout system/dev.nachr.nnshaperd 2>/dev/null; sudo pfctl -a com.apple/nnshaper -F all 2>/dev/null; sudo rm -rf /Library/LaunchDaemons/dev.nachr.nnshaperd.plist /usr/local/bin/nnshaperd /var/run/nnshaper.sock /var/log/nnshaperd.log "/Library/Application Support/nnShaper"; rm -f ~/Library/LaunchAgents/dev.nachr.nnshaper.plist
   ```

---

## Documentation & Building from Source

- **Build, Test & DMG Packaging**: See [docs/BUILD.md](docs/BUILD.md) (prerequisites, `Makefile` targets, ad-hoc signing, `make bundle`, `make dmg`, and daemon dev workflow).
- **Architecture & Technical Design**: See [docs/DESIGN.md](docs/DESIGN.md).

---

## License

Licensed under the [MIT License](LICENSE).
