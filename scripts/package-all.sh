#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

WIN_HOST="${WIN_BUILD_HOST:-}"
WIN_DIR="${WIN_BUILD_DIR:-nnshaper-build}"
WIN_DIVERT_DIR="${WIN_DIVERT_DIR:-}"
MAC_VERSION="${VERSION:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' "${ROOT_DIR}/daemon/Cargo.toml" | head -n 1)}"
MAC_VERSION="${MAC_VERSION:-0.1.0}"
WIN_VERSION="$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1], encoding="utf-8"))["version"])' "${ROOT_DIR}/win-app/src-tauri/tauri.conf.json")"
SKIP_DMG_STYLE="${SKIP_DMG_STYLE:-0}"
DO_MAC=1
DO_WIN=1
SEQUENTIAL=0
DO_CLEAN=0

usage() {
  cat <<EOF
Usage: $(basename "$0") [options]

Build and package nnShaper for macOS (arm64 DMG) and Windows (x64 NSIS installer via SSH).
Outputs are collected into ./build/ and verified with SHA-256 checksums.

Options:
  --win-host <host>         Remote Windows SSH host (or set WIN_BUILD_HOST)
  --win-dir <path>          Remote Windows build dir (default: nnshaper-build, or WIN_BUILD_DIR)
  --win-divert-dir <path>   Custom WinDivert SDK dir on Windows host (or WIN_DIVERT_DIR)
  --version <ver>           Override macOS bundle/DMG version (default: daemon/Cargo.toml)
  --mac-only                Build macOS DMG only
  --win-only                Build Windows installer only
  --sequential              Run macOS and Windows builds sequentially instead of in parallel
  --clean                   Clean previous installer artifacts before building
  --skip-dmg-style          Skip Finder styling when packaging macOS DMG
  -h, --help                Show this help message

Examples:
  WIN_BUILD_HOST=my-win-pc $(basename "$0")
  $(basename "$0") --win-host my-win-pc --win-dir C:\\dev\\nnshaper-build
  $(basename "$0") --mac-only --skip-dmg-style
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --win-host)
      WIN_HOST="${2:-}"; shift 2 ;;
    --win-dir)
      WIN_DIR="${2:-}"; shift 2 ;;
    --win-divert-dir)
      WIN_DIVERT_DIR="${2:-}"; shift 2 ;;
    --version)
      MAC_VERSION="${2:-}"; shift 2 ;;
    --mac-only)
      DO_MAC=1; DO_WIN=0; shift ;;
    --win-only)
      DO_MAC=0; DO_WIN=1; shift ;;
    --sequential)
      SEQUENTIAL=1; shift ;;
    --clean)
      DO_CLEAN=1; shift ;;
    --skip-dmg-style)
      SKIP_DMG_STYLE=1; shift ;;
    -h|--help)
      usage; exit 0 ;;
    *)
      echo "ERROR: Unknown option: $1" >&2
      usage >&2
      exit 2 ;;
  esac
done

if [[ "${DO_MAC}" -eq 0 && "${DO_WIN}" -eq 0 ]]; then
  echo "ERROR: Nothing to build." >&2
  exit 2
fi

if [[ "${DO_WIN}" -eq 1 && -z "${WIN_HOST}" ]]; then
  echo "ERROR: Windows build host is required. Pass --win-host <ssh-host> or set WIN_BUILD_HOST." >&2
  echo "       (Or pass --mac-only to package macOS only.)" >&2
  exit 2
fi

if [[ "${DO_MAC}" -eq 1 && "${DO_WIN}" -eq 1 && "${MAC_VERSION}" != "${WIN_VERSION}" ]]; then
  echo "WARNING: Version mismatch (macOS=${MAC_VERSION}, Windows=${WIN_VERSION})." >&2
  echo "         Sync daemon/Cargo.toml, win-app/src-tauri/Cargo.toml, and win-app/src-tauri/tauri.conf.json." >&2
fi

mkdir -p "${ROOT_DIR}/build"

if [[ "${DO_CLEAN}" -eq 1 ]]; then
  echo "==> Cleaning local build artifacts..."
  rm -f "${ROOT_DIR}"/build/nnShaper*.dmg* "${ROOT_DIR}"/build/nnShaper*_x64-setup.exe*
fi

MAC_DMG="nnShaper-v${MAC_VERSION}-arm64.dmg"
WIN_INSTALLER="nnShaper_${WIN_VERSION}_x64-setup.exe"

SSH_OPTS=(-o BatchMode=yes -o ConnectTimeout=10)

if [[ "${DO_WIN}" -eq 1 ]]; then
  echo "==> Checking SSH connectivity to Windows host '${WIN_HOST}'..."
  if ! ssh "${SSH_OPTS[@]}" "${WIN_HOST}" "echo ok" >/dev/null 2>&1; then
    echo "ERROR: Cannot connect to Windows host '${WIN_HOST}' via batch SSH." >&2
    exit 1
  fi
fi

build_macos() {
  echo "==> [macOS] Building and packaging ${MAC_DMG}..."
  cd "${ROOT_DIR}"
  VERSION="${MAC_VERSION}" SKIP_DMG_STYLE="${SKIP_DMG_STYLE}" make dmg
  codesign --verify --deep --strict "${ROOT_DIR}/build/nnShaper.app"
  echo "==> [macOS] Done: build/${MAC_DMG}"
}

build_windows() {
  echo "==> [Windows] Preparing remote directory '${WIN_DIR}' on ${WIN_HOST}..."
  # Escape single quotes for PowerShell single-quoted string literals.
  local ps_dir="${WIN_DIR//\'/\'\'}"
  local ps_divert="${WIN_DIVERT_DIR//\'/\'\'}"

  ssh "${SSH_OPTS[@]}" "${WIN_HOST}" "powershell -NoProfile -Command \"\$d='${ps_dir}'; New-Item -ItemType Directory -Force -Path \$d | Out-Null; foreach (\$sub in @('daemon\\src','win-app\\src','win-app\\src-tauri\\src')) { \$p = Join-Path \$d \$sub; if (Test-Path \$p) { Remove-Item -Recurse -Force \$p } }\""

  echo "==> [Windows] Syncing source files to ${WIN_HOST}:${WIN_DIR}..."
  COPYFILE_DISABLE=1 tar -cf - -C "${ROOT_DIR}" \
    --exclude='daemon/target' \
    --exclude='win-app/node_modules' \
    --exclude='win-app/dist' \
    --exclude='win-app/src-tauri/target' \
    --exclude='win-app/src-tauri/resources/daemon' \
    --exclude='._*' \
    --exclude='.DS_Store' \
    daemon win-app scripts/build-windows.ps1 LICENSE \
    | ssh "${SSH_OPTS[@]}" "${WIN_HOST}" "tar -xmf - -C \"${WIN_DIR}\""

  local ps_args=""
  if [[ "${DO_CLEAN}" -eq 1 ]]; then
    ps_args="${ps_args} -Clean"
  fi
  if [[ -n "${WIN_DIVERT_DIR}" ]]; then
    ps_args="${ps_args} -WinDivertDir '${ps_divert}'"
  fi

  echo "==> [Windows] Running remote build-windows.ps1..."
  ssh "${SSH_OPTS[@]}" "${WIN_HOST}" "powershell -NoProfile -ExecutionPolicy Bypass -Command \"Set-Location -LiteralPath '${ps_dir}'; .\\scripts\\build-windows.ps1${ps_args}\""

  echo "==> [Windows] Pulling installer and checksum back to build/..."
  ssh "${SSH_OPTS[@]}" "${WIN_HOST}" "powershell -NoProfile -Command \"Set-Location -LiteralPath (Join-Path '${ps_dir}' 'build'); tar -cf - '${WIN_INSTALLER}' '${WIN_INSTALLER}.sha256'\"" \
    | tar -xmf - -C "${ROOT_DIR}/build"

  echo "==> [Windows] Done: build/${WIN_INSTALLER}"
}

if [[ "${DO_MAC}" -eq 1 && "${DO_WIN}" -eq 1 && "${SEQUENTIAL}" -eq 0 ]]; then
  LOG_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nnshaper-pkg-all.XXXXXX")"
  trap 'rm -rf "${LOG_DIR}"' EXIT
  MAC_LOG="${LOG_DIR}/macos.log"
  WIN_LOG="${LOG_DIR}/windows.log"

  echo "==> Starting macOS and Windows builds in parallel..."
  ( build_macos ) >"${MAC_LOG}" 2>&1 &
  MAC_PID=$!
  ( build_windows ) >"${WIN_LOG}" 2>&1 &
  WIN_PID=$!

  MAC_RC=0
  WIN_RC=0
  wait "${MAC_PID}" || MAC_RC=$?
  wait "${WIN_PID}" || WIN_RC=$?

  if [[ "${MAC_RC}" -ne 0 ]]; then
    echo "=== [macOS BUILD FAILED (exit ${MAC_RC})] ===" >&2
    cat "${MAC_LOG}" >&2
  else
    echo "==> [macOS] Build succeeded."
  fi

  if [[ "${WIN_RC}" -ne 0 ]]; then
    echo "=== [Windows BUILD FAILED (exit ${WIN_RC})] ===" >&2
    cat "${WIN_LOG}" >&2
  else
    echo "==> [Windows] Build succeeded."
  fi

  if [[ "${MAC_RC}" -ne 0 || "${WIN_RC}" -ne 0 ]]; then
    exit 1
  fi
else
  if [[ "${DO_MAC}" -eq 1 ]]; then
    build_macos
  fi
  if [[ "${DO_WIN}" -eq 1 ]]; then
    build_windows
  fi
fi

echo "==> Verifying SHA-256 checksums..."
if [[ "${DO_MAC}" -eq 1 ]]; then
  (cd "${ROOT_DIR}/build" && shasum -a 256 -c "${MAC_DMG}.sha256")
fi
if [[ "${DO_WIN}" -eq 1 ]]; then
  (cd "${ROOT_DIR}/build" && shasum -a 256 -c "${WIN_INSTALLER}.sha256")
fi

echo ""
echo "==> All requested artifacts ready in ${ROOT_DIR}/build/:"
if [[ "${DO_MAC}" -eq 1 ]]; then
  ls -lh "${ROOT_DIR}/build/${MAC_DMG}" "${ROOT_DIR}/build/${MAC_DMG}.sha256"
fi
if [[ "${DO_WIN}" -eq 1 ]]; then
  ls -lh "${ROOT_DIR}/build/${WIN_INSTALLER}" "${ROOT_DIR}/build/${WIN_INSTALLER}.sha256"
fi
