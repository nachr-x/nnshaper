import AppKit
import SwiftUI

struct DualArrowMark: View {
    var upColor: Color = Theme.menuUpload
    var downColor: Color = Theme.menuDownload
    var showDivider: Bool = false

    var body: some View {
        Canvas { ctx, size in
            let w = size.width
            let h = size.height
            let lx = w * 0.32
            let rx = w * 0.68

            // Up arrow (left)
            var up = Path()
            up.move(to: CGPoint(x: lx, y: h * 0.82))
            up.addLine(to: CGPoint(x: lx, y: h * 0.18))
            up.move(to: CGPoint(x: lx - w * 0.14, y: h * 0.34))
            up.addLine(to: CGPoint(x: lx, y: h * 0.18))
            up.addLine(to: CGPoint(x: lx + w * 0.14, y: h * 0.34))
            ctx.stroke(up, with: .color(upColor), style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round))

            // Down arrow (right)
            var down = Path()
            down.move(to: CGPoint(x: rx, y: h * 0.18))
            down.addLine(to: CGPoint(x: rx, y: h * 0.82))
            down.move(to: CGPoint(x: rx - w * 0.14, y: h * 0.66))
            down.addLine(to: CGPoint(x: rx, y: h * 0.82))
            down.addLine(to: CGPoint(x: rx + w * 0.14, y: h * 0.66))
            ctx.stroke(down, with: .color(downColor), style: StrokeStyle(lineWidth: 1.5, lineCap: .round, lineJoin: .round))

            if showDivider {
                var mid = Path()
                mid.move(to: CGPoint(x: w * 0.14, y: h * 0.5))
                mid.addLine(to: CGPoint(x: w * 0.86, y: h * 0.5))
                ctx.stroke(mid, with: .color(Theme.outline.opacity(0.7)), style: StrokeStyle(lineWidth: 1.1, dash: [2, 2]))
            }
        }
    }
}

enum MenuBarImageRenderer {
    struct RenderKey: Equatable {
        let txText: String
        let rxText: String
        let txIdle: Bool
        let rxIdle: Bool
    }

    private static let height: CGFloat = 22.0
    private static let hPad: CGFloat = 2.0
    private static let arrowColWidth: CGFloat = 7.0
    private static let gap: CGFloat = 2.5
    private static let minTextColWidth: CGFloat = 50.0
    private static let topCenterY: CGFloat = 6.0
    private static let bottomCenterY: CGFloat = 16.0

    private static let font = NSFont.monospacedDigitSystemFont(ofSize: 9.5, weight: .medium)
    private static let symbolConfig = NSImage.SymbolConfiguration(pointSize: 7.0, weight: .semibold)
    private static let upArrow = NSImage(systemSymbolName: "arrow.up", accessibilityDescription: "Upload")?
        .withSymbolConfiguration(symbolConfig)
    private static let downArrow = NSImage(systemSymbolName: "arrow.down", accessibilityDescription: "Download")?
        .withSymbolConfiguration(symbolConfig)

    static func render(key: RenderKey) -> NSImage {
        let txAttr = NSAttributedString(
            string: key.txText,
            attributes: [
                .font: font,
                .foregroundColor: NSColor.black.withAlphaComponent(key.txIdle ? 0.72 : 1.0),
            ]
        )
        let rxAttr = NSAttributedString(
            string: key.rxText,
            attributes: [
                .font: font,
                .foregroundColor: NSColor.black.withAlphaComponent(key.rxIdle ? 0.72 : 1.0),
            ]
        )

        let txSize = txAttr.size()
        let rxSize = rxAttr.size()
        let textColWidth = ceil(max(minTextColWidth, max(txSize.width, rxSize.width)))
        let totalWidth = ceil(hPad + arrowColWidth + gap + textColWidth + hPad)
        let textX = hPad + arrowColWidth + gap

        let image = NSImage(size: NSSize(width: totalWidth, height: height), flipped: true) { _ in
            if let symbol = upArrow {
                let symSize = symbol.size
                let rect = NSRect(
                    x: hPad + (arrowColWidth - symSize.width) / 2.0,
                    y: topCenterY - symSize.height / 2.0,
                    width: symSize.width,
                    height: symSize.height
                )
                symbol.draw(
                    in: rect,
                    from: .zero,
                    operation: .sourceOver,
                    fraction: key.txIdle ? 0.45 : 0.65,
                    respectFlipped: true,
                    hints: nil
                )
            }

            if let symbol = downArrow {
                let symSize = symbol.size
                let rect = NSRect(
                    x: hPad + (arrowColWidth - symSize.width) / 2.0,
                    y: bottomCenterY - symSize.height / 2.0,
                    width: symSize.width,
                    height: symSize.height
                )
                symbol.draw(
                    in: rect,
                    from: .zero,
                    operation: .sourceOver,
                    fraction: key.rxIdle ? 0.45 : 0.65,
                    respectFlipped: true,
                    hints: nil
                )
            }

            txAttr.draw(at: NSPoint(
                x: textX + textColWidth - txSize.width,
                y: topCenterY - txSize.height / 2.0
            ))
            rxAttr.draw(at: NSPoint(
                x: textX + textColWidth - rxSize.width,
                y: bottomCenterY - rxSize.height / 2.0
            ))
            return true
        }
        image.isTemplate = true
        return image
    }
}
