#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
VERSION="${VERSION:-$(sed -n 's/^version = "\([^"]*\)"/\1/p' "${ROOT_DIR}/daemon/Cargo.toml" | head -n 1)}"
VERSION="${VERSION:-0.1.0}"

APP_BUNDLE="${ROOT_DIR}/build/nnShaper.app"
if [[ ! -x "${APP_BUNDLE}/Contents/MacOS/nnShaper" || ! -x "${APP_BUNDLE}/Contents/Resources/nnshaperd" ]]; then
  echo "ERROR: Missing bundled app at ${APP_BUNDLE}. Run 'make bundle' first." >&2
  exit 1
fi

codesign --verify --deep --strict "${APP_BUNDLE}"

VOL_NAME="nnShaper"
DMG_NAME="nnShaper-v${VERSION}-arm64.dmg"
DMG_PATH="${ROOT_DIR}/build/${DMG_NAME}"
SHA_PATH="${DMG_PATH}.sha256"
BG_TIFF="${ROOT_DIR}/assets/dmg-background.tiff"
VOL_ICON="${ROOT_DIR}/assets/AppIcon.icns"

WORK_DIR="$(mktemp -d "${TMPDIR:-/tmp}/nnshaper-dmg.XXXXXX")"
STAGING_DIR="${WORK_DIR}/staging"
RW_DMG="${WORK_DIR}/nnShaper-rw.dmg"
MOUNT_DEV=""
MOUNT_DIR=""

detach_volume() {
  local target="$1"
  [[ -n "${target}" ]] || return 0
  for _ in 1 2 3 4 5; do
    if hdiutil detach "${target}" -quiet >/dev/null 2>&1; then
      return 0
    fi
    sleep 1
  done
  hdiutil detach "${target}" -force -quiet >/dev/null 2>&1 || true
}

cleanup() {
  if [[ -n "${MOUNT_DEV}" ]]; then
    detach_volume "${MOUNT_DEV}"
    MOUNT_DEV=""
  elif [[ -n "${MOUNT_DIR}" && -d "${MOUNT_DIR}" ]]; then
    detach_volume "${MOUNT_DIR}"
    MOUNT_DIR=""
  fi
  rm -rf "${WORK_DIR}"
}
trap cleanup EXIT

mkdir -p "${STAGING_DIR}"
ditto "${APP_BUNDLE}" "${STAGING_DIR}/nnShaper.app"
ln -s /Applications "${STAGING_DIR}/Applications"
if [[ -f "${BG_TIFF}" ]]; then
  mkdir -p "${STAGING_DIR}/.background"
  cp "${BG_TIFF}" "${STAGING_DIR}/.background/dmg-background.tiff"
fi
if [[ -f "${VOL_ICON}" ]]; then
  cp "${VOL_ICON}" "${STAGING_DIR}/.VolumeIcon.icns"
fi

STAGE_MB="$(du -sm "${STAGING_DIR}" | awk '{print $1}')"
DMG_SIZE_MB=$((STAGE_MB + 32))
if [[ "${DMG_SIZE_MB}" -lt 48 ]]; then
  DMG_SIZE_MB=48
fi

rm -f "${DMG_PATH}" "${SHA_PATH}"

hdiutil create \
  -srcfolder "${STAGING_DIR}" \
  -volname "${VOL_NAME}" \
  -fs HFS+ \
  -fsargs "-c c=64,a=16,e=16" \
  -format UDRW \
  -size "${DMG_SIZE_MB}m" \
  "${RW_DMG}" >/dev/null

ATTACH_PLIST="${WORK_DIR}/attach.plist"
hdiutil attach -readwrite -noverify -noautoopen -plist "${RW_DMG}" > "${ATTACH_PLIST}"

read -r MOUNT_DEV MOUNT_DIR < <(python3 - "${ATTACH_PLIST}" <<'PY'
import plistlib, sys
with open(sys.argv[1], "rb") as f:
    data = plistlib.load(f)
dev = ""
mnt = ""
for ent in data.get("system-entities", []):
    if ent.get("mount-point"):
        dev = ent.get("dev-entry", "")
        mnt = ent.get("mount-point", "")
        break
print(f"{dev}\t{mnt}")
PY
)

if [[ -z "${MOUNT_DIR}" || ! -d "${MOUNT_DIR}" ]]; then
  echo "ERROR: Failed to determine mounted DMG volume path" >&2
  exit 1
fi

if [[ -f "${MOUNT_DIR}/.VolumeIcon.icns" ]] && command -v SetFile >/dev/null 2>&1; then
  SetFile -a C "${MOUNT_DIR}" || true
  SetFile -a V "${MOUNT_DIR}/.VolumeIcon.icns" || true
fi
if [[ -d "${MOUNT_DIR}/.background" ]] && command -v SetFile >/dev/null 2>&1; then
  SetFile -a V "${MOUNT_DIR}/.background" || true
fi

STYLING_STATUS="plain (SKIP_DMG_STYLE=1)"
if [[ "${SKIP_DMG_STYLE:-0}" != "1" ]]; then
  python3 - "${MOUNT_DIR}" "${VOL_NAME}" ".background/dmg-background.tiff" <<'PY'
import os
import plistlib
import struct
import sys
from pathlib import Path

MAC_EPOCH_OFFSET = 2082844800

def to_mac_ts(unix_ts: float) -> int:
    return max(0, min(0xFFFFFFFF, int(unix_ts) + MAC_EPOCH_OFFSET))

def pascal_padded(text: str, total_size: int) -> bytes:
    raw = text.encode("mac_roman", errors="replace")[: total_size - 1]
    return bytes([len(raw)]) + raw + b"\x00" * (total_size - 1 - len(raw))

def alias_tag(tag: int, payload: bytes) -> bytes:
    pad = b"\x00" if (len(payload) % 2 == 1) else b""
    return struct.pack(">hH", tag, len(payload)) + payload + pad

def build_alias_v2(volume_root: Path, target_file: Path, volume_name: str) -> bytes:
    vol_root = volume_root.resolve()
    target = target_file.resolve()
    rel_parts = target.relative_to(vol_root).parts
    file_name = rel_parts[-1]
    parent_dir = target.parent
    parent_name = parent_dir.name if parent_dir != vol_root else volume_name

    vol_st = os.stat(vol_root)
    parent_st = os.stat(parent_dir)
    file_st = os.stat(target)

    cnid_path = []
    cur = parent_dir
    while cur != vol_root and cur != cur.parent:
        cnid_path.append(os.stat(cur).st_ino & 0xFFFFFFFF)
        cur = cur.parent

    extras = bytearray()
    extras += alias_tag(0, parent_name.encode("utf-8"))
    if cnid_path:
        extras += alias_tag(1, struct.pack(f">{len(cnid_path)}I", *cnid_path))
    extras += alias_tag(2, ":".join([volume_name, *rel_parts]).encode("mac_roman", errors="replace"))
    extras += alias_tag(14, struct.pack(">H", len(file_name)) + file_name.encode("utf-16-be"))
    extras += alias_tag(15, struct.pack(">H", len(volume_name)) + volume_name.encode("utf-16-be"))
    extras += alias_tag(18, ("/" + "/".join(rel_parts)).encode("utf-8"))
    extras += alias_tag(19, f"/Volumes/{volume_name}".encode("utf-8"))
    extras += struct.pack(">hH", -1, 0)

    total_len = 150 + len(extras)
    header = struct.pack(
        ">4sHHH28sI2sHI64sII4s4shhIH10s",
        b"\x00\x00\x00\x00",
        total_len,
        2,
        0,
        pascal_padded(volume_name, 28),
        to_mac_ts(getattr(vol_st, "st_birthtime", vol_st.st_mtime)),
        b"H+",
        5,
        parent_st.st_ino & 0xFFFFFFFF,
        pascal_padded(file_name, 64),
        file_st.st_ino & 0xFFFFFFFF,
        to_mac_ts(getattr(file_st, "st_birthtime", file_st.st_mtime)),
        b"\x00\x00\x00\x00",
        b"\x00\x00\x00\x00",
        -1,
        -1,
        0x00000D02,
        0,
        b"\x00" * 10,
    )
    return header + bytes(extras)

def encode_record(filename: str, code: bytes, dtype: bytes, payload: bytes) -> bytes:
    u16 = filename.encode("utf-16-be")
    out = bytearray(struct.pack(">I", len(u16) // 2) + u16 + code + dtype)
    if dtype == b"blob":
        out += struct.pack(">I", len(payload)) + payload
    else:
        out += payload
    return bytes(out)

def write_ds_store(ds_store_path: Path, records: list[tuple[str, bytes, bytes, bytes]]) -> None:
    sorted_records = sorted(records, key=lambda r: (r[0].lower(), r[1]))
    leaf = bytearray(struct.pack(">II", 0, len(sorted_records)))
    for rec in sorted_records:
        leaf += encode_record(*rec)
    if len(leaf) > 0x1000:
        raise RuntimeError(f"B-tree leaf overflow ({len(leaf)} > 4096 bytes)")
    leaf += b"\x00" * (0x1000 - len(leaf))

    dsdb = struct.pack(">IIIII", 2, 0, len(sorted_records), 1, 0x1000) + b"\x00" * 12
    block_addrs = [0x1000 | 11, 0x0040 | 5, 0x2000 | 12] + [0] * 253
    root = bytearray(struct.pack(">II256I", 3, 0, *block_addrs))
    root += struct.pack(">IB", 1, 4) + b"DSDB" + struct.pack(">I", 1)
    free_map = {5: [0x0020, 0x0060], 7: [0x0080], 8: [0x0100], 9: [0x0200], 10: [0x0400], 11: [0x0800, 0x1800], 12: [0x3000]}
    for exp in range(32):
        offs = free_map.get(exp, [])
        root += struct.pack(">I", len(offs))
        if offs:
            root += struct.pack(f">{len(offs)}I", *offs)
    root += b"\x00" * (0x0800 - len(root))

    buf = bytearray(4 + 0x4000)
    struct.pack_into(">I4sIII16s", buf, 0, 1, b"Bud1", 0x1000, 0x0800, 0x1000, b"\x00" * 16)
    buf[4 + 0x0040 : 4 + 0x0060] = dsdb
    buf[4 + 0x1000 : 4 + 0x1800] = root
    buf[4 + 0x2000 : 4 + 0x3000] = leaf
    ds_store_path.write_bytes(bytes(buf))

vol = Path(sys.argv[1]).resolve()
vol_name = sys.argv[2]
bg_rel = sys.argv[3]

bwsp = {
    "ContainerShowSidebar": False,
    "ShowPathbar": False,
    "ShowSidebar": False,
    "ShowStatusBar": False,
    "ShowTabView": False,
    "ShowToolbar": False,
    "SidebarWidth": 0,
    "WindowBounds": "{{260, 420}, {660, 428}}",
}
icvp: dict[str, object] = {
    "arrangeBy": "none",
    "backgroundColorBlue": 0.133,
    "backgroundColorGreen": 0.078,
    "backgroundColorRed": 0.055,
    "backgroundType": 1,
    "gridOffsetX": 0.0,
    "gridOffsetY": 0.0,
    "gridSpacing": 100.0,
    "iconSize": 128.0,
    "labelOnBottom": True,
    "showIconPreview": True,
    "showItemInfo": False,
    "textSize": 13.0,
    "viewOptionsVersion": 1,
}
bg_path = vol / bg_rel
if bg_path.is_file():
    icvp["backgroundType"] = 2
    icvp["backgroundImageAlias"] = build_alias_v2(vol, bg_path, vol_name)

records = [
    (".", b"vstl", b"type", b"icnv"),
    (".", b"bwsp", b"blob", plistlib.dumps(bwsp, fmt=plistlib.FMT_BINARY)),
    (".", b"icvp", b"blob", plistlib.dumps(icvp, fmt=plistlib.FMT_BINARY)),
    ("nnShaper.app", b"Iloc", b"blob", struct.pack(">II6s2s", 180, 194, b"\xff" * 6, b"\x00\x00")),
    ("Applications", b"Iloc", b"blob", struct.pack(">II6s2s", 480, 194, b"\xff" * 6, b"\x00\x00")),
]
write_ds_store(vol / ".DS_Store", records)
print(f"Wrote Finder layout to {vol / '.DS_Store'} ({len(records)} records)")
PY
  STYLING_STATUS="styled (.DS_Store + background + VolumeIcon)"
fi

chmod -Rf go-w "${MOUNT_DIR}" 2>/dev/null || true
rm -rf "${MOUNT_DIR}/.fseventsd" 2>/dev/null || true
sync
sleep 2

detach_volume "${MOUNT_DEV}"
MOUNT_DEV=""
MOUNT_DIR=""

hdiutil convert "${RW_DMG}" -format UDZO -imagekey zlib-level=9 -o "${DMG_PATH}" >/dev/null
hdiutil verify "${DMG_PATH}" >/dev/null

(cd "${ROOT_DIR}/build" && shasum -a 256 "${DMG_NAME}" > "${SHA_PATH}")

DMG_SIZE="$(du -h "${DMG_PATH}" | awk '{print $1}')"
echo "Packaged ${DMG_PATH} (${DMG_SIZE}) [${STYLING_STATUS}]"
cat "${SHA_PATH}"
