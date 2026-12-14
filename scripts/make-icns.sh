#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"

SRC_ICON="${1:-${ROOT_DIR}/design/icon.jpeg}"
ASSETS_DIR="${ROOT_DIR}/assets"
OUT_PNG="${ASSETS_DIR}/AppIcon.png"
OUT_ICNS="${ASSETS_DIR}/AppIcon.icns"

if [[ ! -f "${SRC_ICON}" ]]; then
  echo "ERROR: Source icon not found: ${SRC_ICON}" >&2
  exit 1
fi

mkdir -p "${ASSETS_DIR}"

TMP_DIR="$(mktemp -d /tmp/nnshaper_icon.XXXXXX)"
trap 'rm -rf "${TMP_DIR}"' EXIT

SWIFT_HELPER="${TMP_DIR}/render_icon.swift"
cat > "${SWIFT_HELPER}" <<'SWIFT'
import AppKit
import QuartzCore

let args = CommandLine.arguments
guard args.count >= 3 else {
    fputs("Usage: render_icon.swift <src> <dst_png>\n", stderr)
    exit(1)
}

let srcPath = args[1]
let dstPath = args[2]

guard let srcImage = NSImage(contentsOfFile: srcPath),
      let srcCG = srcImage.cgImage(forProposedRect: nil, context: nil, hints: nil) else {
    fputs("Failed to load source image\n", stderr)
    exit(1)
}

// Crop to measured inner squircle of design/icon.jpeg (x=173, y=172, w=678, h=678)
let cropRect = CGRect(x: 173, y: 172, width: 678, height: 678)
guard let croppedCG = srcCG.cropping(to: cropRect) else {
    fputs("Failed to crop source image\n", stderr)
    exit(1)
}

let canvasSize = 1024
let iconSize: CGFloat = 824
let origin = (CGFloat(canvasSize) - iconSize) / 2.0

guard let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil,
    pixelsWide: canvasSize,
    pixelsHigh: canvasSize,
    bitsPerSample: 8,
    samplesPerPixel: 4,
    hasAlpha: true,
    isPlanar: false,
    colorSpaceName: .deviceRGB,
    bytesPerRow: 0,
    bitsPerPixel: 0
) else {
    fputs("Failed to create bitmap rep\n", stderr)
    exit(1)
}
rep.size = NSSize(width: canvasSize, height: canvasSize)

NSGraphicsContext.saveGraphicsState()
guard let nsCtx = NSGraphicsContext(bitmapImageRep: rep) else {
    fputs("Failed to create graphics context\n", stderr)
    exit(1)
}
NSGraphicsContext.current = nsCtx
let cgCtx = nsCtx.cgContext
cgCtx.interpolationQuality = .high
cgCtx.setShouldAntialias(true)
cgCtx.setAllowsAntialiasing(true)

// Build Apple HIG continuous squircle shadow + clipped artwork via CoreAnimation layers
let rootLayer = CALayer()
rootLayer.frame = CGRect(x: 0, y: 0, width: canvasSize, height: canvasSize)
rootLayer.backgroundColor = NSColor.clear.cgColor

let shadowLayer = CALayer()
shadowLayer.frame = CGRect(x: origin, y: origin, width: iconSize, height: iconSize)
shadowLayer.cornerRadius = iconSize * 0.225
shadowLayer.cornerCurve = .continuous
shadowLayer.backgroundColor = NSColor.black.cgColor
shadowLayer.shadowColor = NSColor.black.cgColor
shadowLayer.shadowOpacity = 0.36
shadowLayer.shadowRadius = 22
shadowLayer.shadowOffset = CGSize(width: 0, height: -12)

let contentLayer = CALayer()
contentLayer.frame = CGRect(x: origin, y: origin, width: iconSize, height: iconSize)
contentLayer.cornerRadius = iconSize * 0.225
contentLayer.cornerCurve = .continuous
contentLayer.masksToBounds = true
contentLayer.contents = croppedCG
contentLayer.contentsGravity = .resizeAspectFill

rootLayer.addSublayer(shadowLayer)
rootLayer.addSublayer(contentLayer)
rootLayer.render(in: cgCtx)

NSGraphicsContext.restoreGraphicsState()

guard let pngData = rep.representation(using: .png, properties: [:]) else {
    fputs("Failed to encode PNG\n", stderr)
    exit(1)
}
try pngData.write(to: URL(fileURLWithPath: dstPath))
SWIFT

swift "${SWIFT_HELPER}" "${SRC_ICON}" "${OUT_PNG}"

ICONSET_DIR="${TMP_DIR}/AppIcon.iconset"
mkdir -p "${ICONSET_DIR}"

resize_icon() {
  local px="$1"
  local name="$2"
  sips -z "${px}" "${px}" "${OUT_PNG}" --out "${ICONSET_DIR}/${name}" >/dev/null
}

resize_icon 16   "icon_16x16.png"
resize_icon 32   "icon_16x16@2x.png"
resize_icon 32   "icon_32x32.png"
resize_icon 64   "icon_32x32@2x.png"
resize_icon 128  "icon_128x128.png"
resize_icon 256  "icon_128x128@2x.png"
resize_icon 256  "icon_256x256.png"
resize_icon 512  "icon_256x256@2x.png"
resize_icon 512  "icon_512x512.png"
resize_icon 1024 "icon_512x512@2x.png"

iconutil -c icns "${ICONSET_DIR}" -o "${OUT_ICNS}"

echo "Generated ${OUT_PNG} and ${OUT_ICNS}"
