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
        HStack(spacing: 2.5) {
            VStack(spacing: 0) {
                arrowIcon("arrow.up", isIdle: store.menuBarTxBps == 0)
                arrowIcon("arrow.down", isIdle: store.menuBarRxBps == 0)
            }

            VStack(alignment: .trailing, spacing: 0) {
                rateText(store.menuBarTxBps)
                rateText(store.menuBarRxBps)
            }
        }
        .padding(.horizontal, 4)
        .frame(height: 22)
        .fixedSize(horizontal: true, vertical: false)
    }

    private func arrowIcon(_ symbol: String, isIdle: Bool) -> some View {
        Image(systemName: symbol)
            .font(.system(size: 7, weight: .semibold))
            .foregroundColor(Color.primary.opacity(isIdle ? 0.45 : 0.65))
            .frame(width: 7, height: 10, alignment: .center)
    }

    private func rateText(_ rate: UInt64) -> some View {
        let isIdle = (rate == 0)
        return Text(SpeedFormatter.formatMenuBarRate(rate, unit: store.speedUnit, threshold: store.menuBarNoiseThreshold))
            .font(.system(size: 9.5, weight: .medium))
            .monospacedDigit()
            .foregroundColor(Color.primary.opacity(isIdle ? 0.72 : 1.0))
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
            .frame(minWidth: 50, minHeight: 10, maxHeight: 10, alignment: .trailing)
    }
}
