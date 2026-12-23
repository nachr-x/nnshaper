import AppKit
import SwiftUI

struct StatsWindowView: View {
    @ObservedObject var statsStore: StatsStore
    @ObservedObject var appStore: AppStore
    var onOpenSettings: () -> Void

    private var lang: ResolvedLanguage { appStore.lang }

    var body: some View {
        VStack(spacing: 0) {
            toolbar
            Divider().background(Theme.outlineVariant.opacity(0.4))

            if statsStore.isConfirmingClear {
                clearConfirmBanner
            }

            if !appStore.isDaemonConnected && statsStore.stats == nil {
                daemonRequiredView
            } else {
                contentBody
            }
        }
        .frame(minWidth: 680, minHeight: 500)
        .background(Theme.surfaceBase)
    }

    private var toolbar: some View {
        HStack(spacing: 10) {
            // Range Segmented Control
            HStack(spacing: 2) {
                ForEach(StatsRange.allCases) { range in
                    let isSelected = statsStore.selectedRange == range
                    Button {
                        statsStore.selectRange(range)
                    } label: {
                        Text(range.title(in: lang))
                            .font(.system(size: 11.5, weight: .medium))
                            .padding(.horizontal, 10)
                            .padding(.vertical, 5)
                            .background(isSelected ? Theme.surfaceContainerHighest : Color.clear)
                            .foregroundColor(isSelected ? Theme.onSurface : Theme.onSurfaceVariant)
                            .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(2)
            .background(Theme.surfaceLowest)
            .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .stroke(Theme.outlineVariant.opacity(0.55), lineWidth: 1)
            )

            Spacer()

            Button {
                statsStore.refresh()
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "arrow.clockwise")
                        .font(.system(size: 11, weight: .semibold))
                    Text(L10n.statsRefresh(lang))
                        .font(.system(size: 11.5, weight: .medium))
                }
                .foregroundColor(Theme.onSurfaceVariant)
                .padding(.horizontal, 9)
                .padding(.vertical, 5)
                .background(Theme.surfaceContainerHigh)
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .stroke(Theme.outlineVariant.opacity(0.55), lineWidth: 1)
                )
            }
            .buttonStyle(.plain)
            .disabled(statsStore.isLoading)

            Button {
                statsStore.exportCsv(lang: lang)
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "square.and.arrow.up")
                        .font(.system(size: 11, weight: .medium))
                    Text(L10n.statsExportCsv(lang))
                        .font(.system(size: 11.5, weight: .medium))
                }
                .foregroundColor(Theme.onSurfaceVariant)
                .padding(.horizontal, 9)
                .padding(.vertical, 5)
                .background(Theme.surfaceContainerHigh)
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .stroke(Theme.outlineVariant.opacity(0.55), lineWidth: 1)
                )
            }
            .buttonStyle(.plain)
            .disabled(statsStore.stats == nil)

            Button {
                statsStore.isConfirmingClear.toggle()
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "trash")
                        .font(.system(size: 11, weight: .medium))
                    Text(L10n.statsClearHistory(lang))
                        .font(.system(size: 11.5, weight: .medium))
                }
                .foregroundColor(Theme.coralRed)
                .padding(.horizontal, 9)
                .padding(.vertical, 5)
                .background(Theme.surfaceContainerHigh)
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .stroke(Theme.coralRed.opacity(0.35), lineWidth: 1)
                )
            }
            .buttonStyle(.plain)
            .disabled(!appStore.isDaemonConnected && statsStore.stats == nil)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .background(Theme.surfaceContainer.opacity(0.65))
    }

    private var breadcrumbPill: some View {
        HStack(spacing: 5) {
            Button {
                statsStore.clearDrillDown()
            } label: {
                Text(L10n.statsAllApps(lang))
                    .font(.system(size: 11, weight: .medium))
                    .foregroundColor(Theme.electricBlue)
            }
            .buttonStyle(.plain)

            Image(systemName: "chevron.right")
                .font(.system(size: 9, weight: .semibold))
                .foregroundColor(Theme.outline)

            Text(statsStore.selectedDisplayName(lang: lang))
                .font(.system(size: 11, weight: .semibold))
                .foregroundColor(Theme.onSurface)
                .lineLimit(1)
                .truncationMode(.middle)
                .frame(maxWidth: 160, alignment: .leading)

            Button {
                statsStore.clearDrillDown()
            } label: {
                Image(systemName: "xmark.circle.fill")
                    .font(.system(size: 11))
                    .foregroundColor(Theme.onSurfaceVariant.opacity(0.75))
            }
            .buttonStyle(.plain)
            .help(L10n.statsResetView(lang))
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
        .background(Theme.electricBlue.opacity(0.12))
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .stroke(Theme.electricBlue.opacity(0.32), lineWidth: 1)
        )
    }

    private var clearConfirmBanner: some View {
        HStack(spacing: 10) {
            Image(systemName: "exclamationmark.triangle.fill")
                .font(.system(size: 12))
                .foregroundColor(Theme.coralRed)
            Text(
                statsStore.selectedAppKey != nil
                    ? L10n.statsClearConfirmAppMessage(statsStore.selectedDisplayName(lang: lang), lang)
                    : L10n.statsClearConfirmMessage(lang)
            )
            .font(.system(size: 12))
            .foregroundColor(Theme.onSurface)
            Spacer()
            Button {
                statsStore.isConfirmingClear = false
            } label: {
                Text(L10n.cancel(lang))
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundColor(Theme.onSurfaceVariant)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
                    .background(Theme.surfaceContainerHigh)
                    .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
            }
            .buttonStyle(.plain)

            Button {
                statsStore.clearHistory(appKey: statsStore.selectedAppKey)
            } label: {
                Text(L10n.confirm(lang))
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundColor(.white)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
                    .background(Theme.coralRed)
                    .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
            }
            .buttonStyle(.plain)
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .background(Theme.blockedContainer.opacity(0.45))
        .overlay(alignment: .bottom) {
            Divider().background(Theme.coralRed.opacity(0.35))
        }
    }

    private var daemonRequiredView: some View {
        VStack(spacing: 12) {
            Image(systemName: "chart.bar.xaxis")
                .font(.system(size: 32))
                .foregroundColor(Theme.amberThrottle.opacity(0.85))
            Text(L10n.statsDaemonRequiredTitle(lang))
                .font(.system(size: 15, weight: .semibold))
                .foregroundColor(Theme.onSurface)
            Text(L10n.statsDaemonRequiredDesc(lang))
                .font(.system(size: 12.5))
                .foregroundColor(Theme.onSurfaceVariant)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 420)
            Button(action: onOpenSettings) {
                Text(L10n.statsOpenSettings(lang))
                    .font(.system(size: 12.5, weight: .medium))
                    .foregroundColor(.white)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 7)
                    .background(Theme.electricBlue)
                    .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
            }
            .buttonStyle(.plain)
            .padding(.top, 4)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .padding(32)
    }

    private var contentBody: some View {
        VStack(spacing: 12) {
            if statsStore.selectedAppKey != nil || statsStore.exportNotice != nil {
                HStack(spacing: 8) {
                    if statsStore.selectedAppKey != nil {
                        breadcrumbPill
                    }
                    Spacer()
                    if let notice = statsStore.exportNotice {
                        HStack(spacing: 5) {
                            Image(systemName: statsStore.exportNoticeIsError ? "exclamationmark.circle" : "checkmark.circle.fill")
                                .font(.system(size: 11))
                            Text(notice)
                                .font(.system(size: 11.5, weight: .medium))
                        }
                        .foregroundColor(statsStore.exportNoticeIsError ? Theme.coralRed : Theme.emeraldGreen)
                        .padding(.horizontal, 9)
                        .padding(.vertical, 3)
                        .background(
                            (statsStore.exportNoticeIsError ? Theme.coralRed : Theme.emeraldGreen).opacity(0.12)
                        )
                        .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                    }
                }
            }

            if statsStore.errorMessage != nil {
                HStack(spacing: 6) {
                    Image(systemName: "exclamationmark.circle")
                        .font(.system(size: 11.5))
                        .foregroundColor(Theme.coralRed)
                    Text(L10n.statsLoadError(lang))
                        .font(.system(size: 11.5))
                        .foregroundColor(Theme.coralRed)
                    Spacer()
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(Theme.blockedContainer.opacity(0.35))
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            }

            // 1. KPI Summary Cards
            HStack(spacing: 10) {
                kpiCard(
                    title: L10n.statsTotalTraffic(lang),
                    value: SpeedFormatter.formatBytes(statsStore.stats?.totalBytes ?? 0),
                    dotColor: Theme.onSurfaceVariant,
                    valueColor: Theme.onSurface
                )
                kpiCard(
                    title: L10n.download(lang),
                    value: "↓ \(SpeedFormatter.formatBytes(statsStore.stats?.totalRxBytes ?? 0))",
                    dotColor: Theme.electricBlue,
                    valueColor: Theme.electricBlue
                )
                kpiCard(
                    title: L10n.upload(lang),
                    value: "↑ \(SpeedFormatter.formatBytes(statsStore.stats?.totalTxBytes ?? 0))",
                    dotColor: Theme.emeraldGreen,
                    valueColor: Theme.emeraldGreen
                )
            }

            // 2. Stacked Bar Chart Card
            chartCard

            // 3. App Ranking Card
            appRankingCard
        }
        .padding(16)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func kpiCard(title: String, value: String, dotColor: Color, valueColor: Color) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 5) {
                Circle()
                    .fill(dotColor)
                    .frame(width: 6, height: 6)
                Text(title)
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundColor(Theme.onSurfaceVariant)
            }
            Text(value)
                .font(.system(size: 20, weight: .semibold, design: .monospaced))
                .monospacedDigit()
                .foregroundColor(valueColor)
                .lineLimit(1)
                .minimumScaleFactor(0.75)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 14)
        .padding(.vertical, 12)
        .background(Theme.surfaceContainer)
        .clipShape(RoundedRectangle(cornerRadius: Theme.radiusCard, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: Theme.radiusCard, style: .continuous)
                .stroke(Theme.outlineVariant.opacity(0.55), lineWidth: 1)
        )
    }

    private var chartCard: some View {
        let buckets = statsStore.stats?.buckets ?? []
        let hoveredBucket: TrafficBucket? = {
            guard let idx = statsStore.hoveredBucketIndex, idx >= 0, idx < buckets.count else {
                return nil
            }
            return buckets[idx]
        }()

        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 10) {
                Text(L10n.statsTrendTitle(lang))
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundColor(Theme.onSurface)

                if let selectedName = statsStore.selectedAppKey.map({ _ in statsStore.selectedDisplayName(lang: lang) }) {
                    Text("· \(selectedName)")
                        .font(.system(size: 11.5, weight: .medium))
                        .foregroundColor(Theme.electricBlue)
                        .lineLimit(1)
                }

                Spacer()

                if let b = hoveredBucket {
                    HStack(spacing: 10) {
                        Text(b.bucketKey.replacingOccurrences(of: "T", with: " ") + (statsStore.stats?.granularity == "hour" ? ":00" : ""))
                            .font(.system(size: 11, weight: .semibold, design: .monospaced))
                            .foregroundColor(Theme.onSurface)
                        Text("↓ \(SpeedFormatter.formatBytes(b.rxBytes))")
                            .font(.system(size: 11, weight: .medium, design: .monospaced))
                            .foregroundColor(Theme.electricBlue)
                        Text("↑ \(SpeedFormatter.formatBytes(b.txBytes))")
                            .font(.system(size: 11, weight: .medium, design: .monospaced))
                            .foregroundColor(Theme.emeraldGreen)
                        Text("\(L10n.statsSortTotal(lang)): \(SpeedFormatter.formatBytes(b.totalBytes))")
                            .font(.system(size: 11, weight: .medium, design: .monospaced))
                            .foregroundColor(Theme.onSurfaceVariant)
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(Theme.surfaceLowest)
                    .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                } else {
                    HStack(spacing: 10) {
                        HStack(spacing: 4) {
                            RoundedRectangle(cornerRadius: 2).fill(Theme.electricBlue).frame(width: 8, height: 8)
                            Text(L10n.download(lang)).font(.system(size: 10.5)).foregroundColor(Theme.onSurfaceVariant)
                        }
                        HStack(spacing: 4) {
                            RoundedRectangle(cornerRadius: 2).fill(Theme.emeraldGreen).frame(width: 8, height: 8)
                            Text(L10n.upload(lang)).font(.system(size: 10.5)).foregroundColor(Theme.onSurfaceVariant)
                        }
                    }
                }
            }

            StatsBarChartView(
                buckets: buckets,
                hoveredIndex: $statsStore.hoveredBucketIndex
            )
            .frame(height: 155)
        }
        .padding(14)
        .background(Theme.surfaceContainer)
        .clipShape(RoundedRectangle(cornerRadius: Theme.radiusCard, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: Theme.radiusCard, style: .continuous)
                .stroke(Theme.outlineVariant.opacity(0.55), lineWidth: 1)
        )
    }

    private var appRankingCard: some View {
        let apps = statsStore.filteredSortedApps
        let totalAll = max(statsStore.stats?.appsTotalBytes ?? 0, 1)

        return VStack(spacing: 0) {
            // Card Header
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(L10n.statsAppsHeading(apps.count, lang))
                        .font(.system(size: 12.5, weight: .semibold))
                        .foregroundColor(Theme.onSurface)
                    if statsStore.selectedAppKey == nil && !apps.isEmpty {
                        Text(L10n.statsDrillDownHint(lang))
                            .font(.system(size: 10.5))
                            .foregroundColor(Theme.onSurfaceVariant.opacity(0.75))
                    }
                }

                Spacer()

                // Sort Segmented Control
                HStack(spacing: 2) {
                    ForEach(StatsSortField.allCases) { field in
                        let selected = statsStore.sortBy == field
                        Button {
                            statsStore.sortBy = field
                        } label: {
                            Text(field.title(in: lang))
                                .font(.system(size: 10.5, weight: .medium))
                                .padding(.horizontal, 7)
                                .padding(.vertical, 3)
                                .background(selected ? Theme.surfaceContainerHighest : Color.clear)
                                .foregroundColor(selected ? Theme.onSurface : Theme.onSurfaceVariant)
                                .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(2)
                .background(Theme.surfaceLowest)
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .stroke(Theme.outlineVariant.opacity(0.55), lineWidth: 1)
                )

                // Search
                HStack(spacing: 5) {
                    Image(systemName: "magnifyingglass")
                        .font(.system(size: 10.5))
                        .foregroundColor(Theme.onSurfaceVariant)
                    TextField(L10n.statsSearchPlaceholder(lang), text: $statsStore.searchText)
                        .textFieldStyle(.plain)
                        .font(.system(size: 11.5))
                        .foregroundColor(Theme.onSurface)
                }
                .padding(.horizontal, 8)
                .frame(width: 155, height: 24)
                .background(Theme.surfaceLowest)
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .stroke(Theme.outlineVariant.opacity(0.55), lineWidth: 1)
                )
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 10)

            Divider().background(Theme.outlineVariant.opacity(0.4))

            // Column Header
            HStack(spacing: 10) {
                Text(L10n.statsColApp(lang))
                    .frame(maxWidth: .infinity, alignment: .leading)
                Text(L10n.statsColShare(lang))
                    .frame(width: 120, alignment: .leading)
                Text(L10n.download(lang))
                    .frame(width: 82, alignment: .trailing)
                Text(L10n.upload(lang))
                    .frame(width: 82, alignment: .trailing)
                Text(L10n.statsSortTotal(lang))
                    .frame(width: 82, alignment: .trailing)
            }
            .font(.system(size: 10.5, weight: .semibold))
            .foregroundColor(Theme.onSurfaceVariant.opacity(0.8))
            .padding(.horizontal, 14)
            .padding(.vertical, 6)
            .background(Theme.surfaceLowest.opacity(0.5))

            Divider().background(Theme.outlineVariant.opacity(0.35))

            if apps.isEmpty {
                VStack(spacing: 6) {
                    Image(systemName: "chart.bar")
                        .font(.system(size: 20))
                        .foregroundColor(Theme.onSurfaceVariant.opacity(0.45))
                    Text(
                        statsStore.searchText.isEmpty
                            ? L10n.statsNoData(lang)
                            : L10n.noMatchingApps(statsStore.searchText, lang)
                    )
                    .font(.system(size: 12))
                    .foregroundColor(Theme.onSurfaceVariant)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .padding(.vertical, 28)
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(apps) { app in
                            appRow(app: app, totalAll: totalAll)
                            Divider()
                                .background(Theme.outlineVariant.opacity(0.22))
                                .padding(.leading, 44)
                        }
                    }
                }
            }
        }
        .background(Theme.surfaceContainer)
        .clipShape(RoundedRectangle(cornerRadius: Theme.radiusCard, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: Theme.radiusCard, style: .continuous)
                .stroke(Theme.outlineVariant.opacity(0.55), lineWidth: 1)
        )
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func appRow(app: AppStatsEntry, totalAll: UInt64) -> some View {
        let isSelected = statsStore.selectedAppKey == app.appKey
        let share = min(1.0, Double(app.totalBytes) / Double(totalAll))
        let rxRatio = app.totalBytes > 0 ? Double(app.rxBytes) / Double(app.totalBytes) : 0.0
        let displayName = statsStore.displayName(for: app, lang: lang)

        return Button {
            statsStore.toggleAppDrillDown(app.appKey)
        } label: {
            HStack(spacing: 10) {
                HStack(spacing: 8) {
                    if let icon = statsStore.icon(for: app) {
                        Image(nsImage: icon)
                            .resizable()
                            .frame(width: 22, height: 22)
                    } else {
                        ZStack {
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .fill(Theme.surfaceContainerHigh)
                            Image(systemName: app.appKey == "system:other" ? "square.stack.3d.up" : "terminal")
                                .font(.system(size: 11))
                                .foregroundColor(Theme.onSurfaceVariant)
                        }
                        .frame(width: 22, height: 22)
                    }

                    Text(displayName)
                        .font(.system(size: 12.5, weight: isSelected ? .semibold : .medium))
                        .foregroundColor(isSelected ? Theme.electricBlue : Theme.onSurface)
                        .lineLimit(1)
                        .truncationMode(.middle)
                }
                .frame(maxWidth: .infinity, alignment: .leading)

                // Proportion bar + percentage
                HStack(spacing: 6) {
                    GeometryReader { geo in
                        let w = max(0, geo.size.width * share)
                        let rxW = w * rxRatio
                        let txW = max(0, w - rxW)
                        ZStack(alignment: .leading) {
                            Capsule().fill(Theme.surfaceLowest)
                            HStack(spacing: 0) {
                                Rectangle().fill(Theme.electricBlue).frame(width: rxW)
                                Rectangle().fill(Theme.emeraldGreen).frame(width: txW)
                            }
                            .clipShape(Capsule())
                        }
                    }
                    .frame(height: 6)

                    Text(String(format: "%.0f%%", share * 100.0))
                        .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                        .monospacedDigit()
                        .foregroundColor(Theme.onSurfaceVariant)
                        .frame(width: 30, alignment: .trailing)
                }
                .frame(width: 120)

                Text(SpeedFormatter.formatBytes(app.rxBytes))
                    .font(.system(size: 11.5, design: .monospaced))
                    .monospacedDigit()
                    .foregroundColor(Theme.electricBlue)
                    .frame(width: 82, alignment: .trailing)

                Text(SpeedFormatter.formatBytes(app.txBytes))
                    .font(.system(size: 11.5, design: .monospaced))
                    .monospacedDigit()
                    .foregroundColor(Theme.emeraldGreen)
                    .frame(width: 82, alignment: .trailing)

                Text(SpeedFormatter.formatBytes(app.totalBytes))
                    .font(.system(size: 11.5, weight: .semibold, design: .monospaced))
                    .monospacedDigit()
                    .foregroundColor(Theme.onSurface)
                    .frame(width: 82, alignment: .trailing)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .background(isSelected ? Theme.electricBlue.opacity(0.12) : Color.clear)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }
}

private struct StatsBarChartView: View {
    let buckets: [TrafficBucket]
    @Binding var hoveredIndex: Int?

    private var maxValue: Double {
        let raw = buckets.map { Double($0.totalBytes) }.max() ?? 0
        return max(raw, 1024.0)
    }

    var body: some View {
        let labelInsetLeft: CGFloat = 56
        let labelInsetBottom: CGFloat = 20
        let topPad: CGFloat = 8
        let rightPad: CGFloat = 4

        GeometryReader { geo in
            let plotW = max(1, geo.size.width - labelInsetLeft - rightPad)
            let plotH = max(1, geo.size.height - labelInsetBottom - topPad)

            ZStack(alignment: .topLeading) {
                Canvas { context, size in
                    let mx = maxValue
                    // Horizontal dashed gridlines & Y-axis labels
                    let ticks: [Double] = [0.0, 0.5, 1.0]
                    for frac in ticks {
                        let y = topPad + plotH * (1.0 - frac)
                        var gridPath = Path()
                        gridPath.move(to: CGPoint(x: labelInsetLeft, y: y))
                        gridPath.addLine(to: CGPoint(x: size.width - rightPad, y: y))
                        context.stroke(
                            gridPath,
                            with: .color(Theme.outlineVariant.opacity(frac == 0 ? 0.55 : 0.32)),
                            style: StrokeStyle(lineWidth: 1, dash: frac == 0 ? [] : [3, 3])
                        )

                        let labelText = SpeedFormatter.formatBytes(UInt64(mx * frac))
                        let text = Text(labelText)
                            .font(.system(size: 9.5, design: .monospaced))
                            .foregroundColor(Theme.onSurfaceVariant.opacity(0.75))
                        context.draw(
                            text,
                            at: CGPoint(x: labelInsetLeft - 6, y: y),
                            anchor: .trailing
                        )
                    }

                    guard !buckets.isEmpty else { return }
                    let slotW = plotW / CGFloat(buckets.count)
                    let gap = min(4.0, slotW * 0.25)
                    let barW = max(2.0, slotW - gap)

                    let labelStep = buckets.count <= 10 ? 1 : (buckets.count <= 24 ? 3 : 5)

                    for (idx, b) in buckets.enumerated() {
                        let xCenter = labelInsetLeft + slotW * (CGFloat(idx) + 0.5)
                        let barX = xCenter - barW / 2.0

                        // Hover background column
                        if hoveredIndex == idx {
                            let bgRect = CGRect(x: labelInsetLeft + slotW * CGFloat(idx), y: topPad, width: slotW, height: plotH)
                            context.fill(Path(bgRect), with: .color(Theme.onSurface.opacity(0.06)))
                        }

                        let rxH = plotH * CGFloat(Double(b.rxBytes) / mx)
                        let txH = plotH * CGFloat(Double(b.txBytes) / mx)

                        if rxH > 0 {
                            let rxRect = CGRect(x: barX, y: topPad + plotH - rxH, width: barW, height: rxH)
                            let radius: CGFloat = txH > 0 ? 0 : min(3, barW / 2)
                            context.fill(
                                Path(roundedRect: rxRect, cornerRadius: radius),
                                with: .color(Theme.electricBlue.opacity(hoveredIndex == nil || hoveredIndex == idx ? 0.92 : 0.45))
                            )
                        }
                        if txH > 0 {
                            let txRect = CGRect(x: barX, y: topPad + plotH - rxH - txH, width: barW, height: txH)
                            context.fill(
                                Path(roundedRect: txRect, cornerRadius: min(3, barW / 2)),
                                with: .color(Theme.emeraldGreen.opacity(hoveredIndex == nil || hoveredIndex == idx ? 0.92 : 0.45))
                            )
                        }

                        // X-axis label
                        if idx % labelStep == 0 || idx == buckets.count - 1 {
                            let tickText = Text(b.label)
                                .font(.system(size: 9.5, design: .monospaced))
                                .foregroundColor(
                                    hoveredIndex == idx
                                        ? Theme.onSurface
                                        : Theme.onSurfaceVariant.opacity(0.75)
                                )
                            context.draw(
                                tickText,
                                at: CGPoint(x: xCenter, y: topPad + plotH + 11),
                                anchor: .center
                            )
                        }
                    }
                }
                .onContinuousHover { phase in
                    switch phase {
                    case .active(let pt):
                        guard !buckets.isEmpty else {
                            hoveredIndex = nil
                            return
                        }
                        let relX = pt.x - labelInsetLeft
                        if relX >= 0 && relX <= plotW && pt.y >= topPad && pt.y <= topPad + plotH {
                            let idx = Int(relX / plotW * CGFloat(buckets.count))
                            hoveredIndex = max(0, min(buckets.count - 1, idx))
                        } else {
                            hoveredIndex = nil
                        }
                    case .ended:
                        hoveredIndex = nil
                    }
                }
            }
        }
    }
}
