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

1. **Recommended**: Open `nnShaper` **Settings → Uninstall** to stop the background LaunchDaemon, flush `com.apple/nnshaper` rules, and remove `/Library/Application Support/nnShaper/state.json`. Then quit (`⌘Q`) and move `/Applications/nnShaper.app` to Trash.
2. **If you deleted `nnShaper.app` first**, run this cleanup command in Terminal so background rules do not keep running:
   ```zsh
   sudo launchctl bootout system/dev.nachr.nnshaperd 2>/dev/null; sudo pfctl -a com.apple/nnshaper -F all 2>/dev/null; sudo rm -rf /Library/LaunchDaemons/dev.nachr.nnshaperd.plist /usr/local/bin/nnshaperd /var/run/nnshaper.sock /var/log/nnshaperd.log "/Library/Application Support/nnShaper"
   ```

---

## Documentation & Building from Source

- **Build, Test & DMG Packaging**: See [docs/BUILD.md](docs/BUILD.md) (prerequisites, `Makefile` targets, ad-hoc signing, `make bundle`, `make dmg`, and daemon dev workflow).
- **Architecture & Technical Design**: See [docs/DESIGN.md](docs/DESIGN.md).

---

## License

Licensed under the [MIT License](LICENSE).
