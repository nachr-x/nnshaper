#!/usr/bin/env bash
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "Please run as root (sudo bash $0)" >&2
  exit 1
fi

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

DAEMON_SRC=""
if [[ -x "${SCRIPT_DIR}/nnshaperd" ]]; then
  DAEMON_SRC="${SCRIPT_DIR}/nnshaperd"
elif [[ -x "${ROOT_DIR}/daemon/target/release/nnshaperd" ]]; then
  DAEMON_SRC="${ROOT_DIR}/daemon/target/release/nnshaperd"
else
  echo "ERROR: nnshaperd binary not found. Build it first with 'make daemon'." >&2
  exit 1
fi

PLIST_PATH="/Library/LaunchDaemons/dev.nachr.nnshaperd.plist"
BIN_DEST="/usr/local/bin/nnshaperd"

mkdir -p /usr/local/bin
install -m 0755 -o root -g wheel "${DAEMON_SRC}" "${BIN_DEST}"

cat > "${PLIST_PATH}" <<'EOF'
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>dev.nachr.nnshaperd</string>
    <key>ProgramArguments</key>
    <array>
        <string>/usr/local/bin/nnshaperd</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>KeepAlive</key>
    <true/>
    <key>StandardOutPath</key>
    <string>/var/log/nnshaperd.log</string>
    <key>StandardErrorPath</key>
    <string>/var/log/nnshaperd.log</string>
</dict>
</plist>
EOF

chown root:wheel "${PLIST_PATH}"
chmod 0644 "${PLIST_PATH}"

launchctl bootout system/dev.nachr.nnshaperd >/dev/null 2>&1 || true
launchctl bootstrap system "${PLIST_PATH}"
launchctl kickstart -k system/dev.nachr.nnshaperd

echo "nnshaperd installed and started via LaunchDaemon."
