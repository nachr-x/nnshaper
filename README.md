<p align="center">
  <img src="assets/AppIcon.png" width="96" height="96" alt="nnShaper icon" />
</p>

# nnShaper

**Native Network Shaper for macOS** — Menu bar live bandwidth monitor & per-app kernel traffic shaper (`pf` + `dummynet`), built with **SwiftUI + Rust**.

- **No Apple Developer Account ($99/yr) required**
- **Works with SIP enabled**
- **Zero route table conflicts**: coexists seamlessly with Clash/Surge TUN, Tailscale, and corporate VPNs by shaping traffic via an isolated `pf` sub-anchor (`com.apple/nnshaper`) and `dnctl` pipes rather than creating competing `utun` routes.

---

## Architecture

- **`daemon/` (`nnshaperd`, Rust + Darwin `libproc` C shim)**:
  - Collects global interface throughput (`getifaddrs`) and per-PID network deltas (`nettop`).
  - Merges nested helper subprocesses (e.g., Chrome/Electron helpers) into their parent `.app` bundle.
  - Dynamically binds local TCP/UDP ports of throttled/blocked apps to `dnctl` pipes or `block drop quick` rules inside `com.apple/nnshaper`.
  - Exposes a JSON-RPC Unix Domain Socket at `/var/run/nnshaper.sock`.
- **`app/` (`nnShaper.app`, SwiftUI + AppKit)**:
  - Native macOS menu bar item (`LSUIElement`) displaying compact 2-line monospaced upload/download speeds.
  - Translucent popover panel with 60-second dual-line sparkline, `Active / Limited / Blocked` filters, per-app logarithmic throttle sliders, preset chips (`250 KB/s`, `1 MB/s`, `5 MB/s`, `∞`), and one-click `Block Network`.
  - Automatically works out of the box in **Monitor Only** mode without root privileges, and offers one-click LaunchDaemon installation from **Settings** to enable kernel-level throttling and blocking.

---

## Build & Run

### Prerequisites
- macOS 13+ (tested on macOS 27.2.1 arm64)
- Xcode Command Line Tools (`swift`, `clang`)
- Rust toolchain (`cargo`)

### Build `.app` Bundle

```bash
make bundle
open build/nnShaper.app
```

### Enable Per-App Throttling & Blocking
Either click **Monitor Only · Enable Shaper** inside the menu bar popover -> **Install & Start Daemon**, or run:

```bash
make install-daemon
```

To remove the background service later:

```bash
make uninstall-daemon
```

### Run Tests

```bash
make test
```
