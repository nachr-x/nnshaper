import SwiftUI

struct SparklineView: View {
    let history: [SpeedPoint]
    let lang: ResolvedLanguage

    var body: some View {
        VStack(spacing: 4) {
            GeometryReader { geo in
                let w = geo.size.width
                let h = geo.size.height
                let points = history.isEmpty ? [SpeedPoint(rxBps: 0, txBps: 0)] : history
                let peak = max(10_240, points.map { max($0.rxBps, $0.txBps) }.max() ?? 10_240)

                ZStack {
                    // Subtle horizontal dashed grid
                    Canvas { ctx, size in
                        let style = StrokeStyle(lineWidth: 0.75, dash: [2, 3])
                        for ratio in [0.33, 0.66] {
                            let y = size.height * ratio
                            var p = Path()
                            p.move(to: CGPoint(x: 0, y: y))
                            p.addLine(to: CGPoint(x: size.width, y: y))
                            ctx.stroke(p, with: .color(Theme.outlineVariant.opacity(0.4)), style: style)
                        }
                    }

                    // Download Area + Line (Electric Blue)
                    areaPath(points: points.map { $0.rxBps }, peak: peak, width: w, height: h)
                        .fill(
                            LinearGradient(
                                colors: [Theme.electricBlue.opacity(0.32), Theme.electricBlue.opacity(0.0)],
                                startPoint: .top,
                                endPoint: .bottom
                            )
                        )
                    linePath(points: points.map { $0.rxBps }, peak: peak, width: w, height: h)
                        .stroke(Theme.electricBlue, style: StrokeStyle(lineWidth: 1.6, lineCap: .round, lineJoin: .round))

                    // Upload Area + Line (Emerald Green)
                    areaPath(points: points.map { $0.txBps }, peak: peak, width: w, height: h)
                        .fill(
                            LinearGradient(
                                colors: [Theme.emeraldGreen.opacity(0.24), Theme.emeraldGreen.opacity(0.0)],
                                startPoint: .top,
                                endPoint: .bottom
                            )
                        )
                    linePath(points: points.map { $0.txBps }, peak: peak, width: w, height: h)
                        .stroke(Theme.emeraldGreen, style: StrokeStyle(lineWidth: 1.4, lineCap: .round, lineJoin: .round))
                }
            }
            .frame(height: 48)
            .padding(.horizontal, 4)
            .padding(.top, 4)
            .background(Theme.surfaceLowest)
            .clipShape(RoundedRectangle(cornerRadius: Theme.radiusSm, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: Theme.radiusSm, style: .continuous)
                    .stroke(Theme.outlineVariant.opacity(0.45), lineWidth: 1)
            )

            HStack {
                Text(L10n.sparklineMinus60s(lang))
                Spacer()
                Text(L10n.sparklineMinus30s(lang))
                Spacer()
                Text(L10n.sparklineNow(lang))
            }
            .font(.system(size: 10, weight: .medium, design: .monospaced))
            .foregroundColor(Theme.onSurfaceVariant.opacity(0.8))
            .padding(.horizontal, 2)
        }
    }

    private func linePath(points: [UInt64], peak: UInt64, width: CGFloat, height: CGFloat) -> Path {
        var path = Path()
        guard points.count > 1 else { return path }
        let usableH = max(4, height - 6)
        let stepX = width / CGFloat(points.count - 1)
        for (idx, val) in points.enumerated() {
            let x = CGFloat(idx) * stepX
            let norm = min(1.0, CGFloat(val) / CGFloat(peak))
            let y = height - 2 - (norm * usableH)
            if idx == 0 {
                path.move(to: CGPoint(x: x, y: y))
            } else {
                path.addLine(to: CGPoint(x: x, y: y))
            }
        }
        return path
    }

    private func areaPath(points: [UInt64], peak: UInt64, width: CGFloat, height: CGFloat) -> Path {
        var path = linePath(points: points, peak: peak, width: width, height: height)
        guard points.count > 1 else { return path }
        path.addLine(to: CGPoint(x: width, y: height))
        path.addLine(to: CGPoint(x: 0, y: height))
        path.closeSubpath()
        return path
    }
}
