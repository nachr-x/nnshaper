#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
VERSION="${VERSION:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' "${ROOT_DIR}/daemon/Cargo.toml" | head -n 1)}"
VERSION="${VERSION:-0.1.0}"

APP_BIN_DIR="$(cd "${ROOT_DIR}/app" && swift build -c release --show-bin-path)"
APP_BIN="${APP_BIN_DIR}/nnShaper"
DAEMON_BIN="${ROOT_DIR}/daemon/target/release/nnshaperd"
CLI_BIN="${ROOT_DIR}/daemon/target/release/nnshaper"
BUNDLE_DIR="${ROOT_DIR}/build/nnShaper.app"

if [[ ! -x "${APP_BIN}" ]]; then
  echo "ERROR: Missing ${APP_BIN}. Run 'cd app && swift build -c release' first." >&2
  exit 1
fi

if [[ ! -x "${DAEMON_BIN}" ]]; then
  echo "ERROR: Missing ${DAEMON_BIN}. Run 'cd daemon && cargo build --release' first." >&2
  exit 1
fi

if [[ ! -x "${CLI_BIN}" ]]; then
  echo "ERROR: Missing ${CLI_BIN}. Run 'cd daemon && cargo build --release' first." >&2
  exit 1
fi

rm -rf "${BUNDLE_DIR}"
mkdir -p "${BUNDLE_DIR}/Contents/MacOS" \
  "${BUNDLE_DIR}/Contents/Resources" \
  "${BUNDLE_DIR}/Contents/Resources/en.lproj" \
  "${BUNDLE_DIR}/Contents/Resources/zh-Hans.lproj"

cp "${APP_BIN}" "${BUNDLE_DIR}/Contents/MacOS/nnShaper"
cp "${DAEMON_BIN}" "${BUNDLE_DIR}/Contents/Resources/nnshaperd"
cp "${CLI_BIN}" "${BUNDLE_DIR}/Contents/Resources/nnshaper"
cp "${SCRIPT_DIR}/install-daemon.sh" "${BUNDLE_DIR}/Contents/Resources/install-daemon.sh"
cp "${SCRIPT_DIR}/uninstall-daemon.sh" "${BUNDLE_DIR}/Contents/Resources/uninstall-daemon.sh"
if [[ -f "${ROOT_DIR}/assets/AppIcon.icns" ]]; then
  cp "${ROOT_DIR}/assets/AppIcon.icns" "${BUNDLE_DIR}/Contents/Resources/AppIcon.icns"
fi

chmod 0755 "${BUNDLE_DIR}/Contents/MacOS/nnShaper" \
  "${BUNDLE_DIR}/Contents/Resources/nnshaperd" \
  "${BUNDLE_DIR}/Contents/Resources/nnshaper" \
  "${BUNDLE_DIR}/Contents/Resources/install-daemon.sh" \
  "${BUNDLE_DIR}/Contents/Resources/uninstall-daemon.sh"

cat > "${BUNDLE_DIR}/Contents/Info.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>CFBundleDevelopmentRegion</key>
    <string>en</string>
    <key>CFBundleLocalizations</key>
    <array>
        <string>en</string>
        <string>zh-Hans</string>
    </array>
    <key>CFBundleExecutable</key>
    <string>nnShaper</string>
    <key>CFBundleIconFile</key>
    <string>AppIcon</string>
    <key>CFBundleIdentifier</key>
    <string>dev.nachr.nnshaper</string>
    <key>CFBundleInfoDictionaryVersion</key>
    <string>6.0</string>
    <key>CFBundleName</key>
    <string>nnShaper</string>
    <key>CFBundleDisplayName</key>
    <string>nnShaper</string>
    <key>CFBundlePackageType</key>
    <string>APPL</string>
    <key>CFBundleShortVersionString</key>
    <string>${VERSION}</string>
    <key>CFBundleVersion</key>
    <string>1</string>
    <key>LSMinimumSystemVersion</key>
    <string>13.0</string>
    <key>LSUIElement</key>
    <true/>
    <key>NSHighResolutionCapable</key>
    <true/>
</dict>
</plist>
EOF

codesign --force --sign - "${BUNDLE_DIR}/Contents/Resources/nnshaperd"
codesign --force --sign - "${BUNDLE_DIR}/Contents/Resources/nnshaper"
codesign --force --sign - "${BUNDLE_DIR}/Contents/MacOS/nnShaper"
codesign --force --sign - "${BUNDLE_DIR}"

echo "Bundled ${BUNDLE_DIR}"
