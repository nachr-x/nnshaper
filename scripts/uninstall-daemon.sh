#!/usr/bin/env bash
set -euo pipefail

if [[ "${EUID}" -ne 0 ]]; then
  echo "Please run as root (sudo bash $0)" >&2
  exit 1
fi

PLIST_PATH="/Library/LaunchDaemons/dev.nachr.nnshaperd.plist"
BIN_DEST="/usr/local/bin/nnshaperd"
STATE_DIR="/Library/Application Support/nnShaper"

launchctl bootout system/dev.nachr.nnshaperd >/dev/null 2>&1 || true
/sbin/pfctl -a com.apple/nnshaper -F all >/dev/null 2>&1 || true
rm -f "${PLIST_PATH}" "${BIN_DEST}" /usr/local/bin/nnshaper /var/run/nnshaper.sock /var/log/nnshaperd.log
rm -rf "${STATE_DIR}"

echo "nnshaperd uninstalled and persisted rules cleared."
