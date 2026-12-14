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

struct MenuBarView: View {
    @ObservedObject var store: AppStore

    var body: some View {
        HStack(spacing: 4) {
            DualArrowMark(upColor: Theme.menuUpload, downColor: Theme.menuDownload)
                .frame(width: 14, height: 14)

            VStack(alignment: .trailing, spacing: 0) {
                Text("↑ \(SpeedFormatter.formatDisplayRate(store.menuBarTxBps, unit: store.speedUnit, threshold: store.menuBarNoiseThreshold))")
                    .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                    .monospacedDigit()
                    .foregroundColor(Theme.menuUpload.opacity(store.menuBarTxBps == 0 ? 0.65 : 1.0))
                    .lineLimit(1)
                Text("↓ \(SpeedFormatter.formatDisplayRate(store.menuBarRxBps, unit: store.speedUnit, threshold: store.menuBarNoiseThreshold))")
                    .font(.system(size: 9.5, weight: .semibold, design: .monospaced))
                    .monospacedDigit()
                    .foregroundColor(Theme.menuDownload.opacity(store.menuBarRxBps == 0 ? 0.65 : 1.0))
                    .lineLimit(1)
            }
            .frame(minWidth: 64, alignment: .trailing)
        }
        .padding(.horizontal, 5)
        .frame(height: 22)
    }
}
