import AppKit
import SwiftUI

struct AppRowView: View {
    @ObservedObject var store: AppStore
    let app: AppTrafficEntry
    let speedUnit: SpeedUnit
    let isExpanded: Bool
    let shaperAvailable: Bool
    let onToggleExpand: () -> Void
    let onApplyRule: (_ downloadBps: UInt64?, _ uploadBps: UInt64?, _ blocked: Bool) -> Void

    private var isHovered: Bool {
        store.hoveredAppId == app.appId
    }

    private var isStagedPreset: Bool {
        store.stagedApps.contains(where: { $0.appId == app.appId }) && app.rule == nil
    }

    private var dlSliderBinding: Binding<Double> {
        Binding(
            get: {
                store.draftDlSlider[app.appId] ?? ThrottleScale.sliderFromBps(app.rule?.downloadLimitBps, unit: speedUnit)
            },
            set: { newVal in
                store.draftDlSlider[app.appId] = newVal
            }
        )
    }

    private var ulSliderBinding: Binding<Double> {
        Binding(
            get: {
                store.draftUlSlider[app.appId] ?? ThrottleScale.sliderFromBps(app.rule?.uploadLimitBps, unit: speedUnit)
            },
            set: { newVal in
                store.draftUlSlider[app.appId] = newVal
            }
        )
    }

    var body: some View {
        VStack(spacing: 0) {
            headerRow

            if isExpanded {
                VStack(alignment: .leading, spacing: 12) {
                    limitSection(direction: .download)
                    limitSection(direction: .upload)
                    blockActionSection
                }
                .padding(.horizontal, 12)
                .padding(.top, 10)
                .padding(.bottom, 12)
                .background(Theme.surfaceLowest.opacity(0.65))
                .overlay(alignment: .top) {
                    Divider().background(Theme.outlineVariant.opacity(0.4))
                }
            }
        }
        .background(rowBackground)
        .clipShape(RoundedRectangle(cornerRadius: Theme.radiusCard, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: Theme.radiusCard, style: .continuous)
                .stroke(isExpanded || isHovered ? Theme.outlineVariant.opacity(0.7) : Color.clear, lineWidth: 1)
        )
        .opacity(app.isBlocked && !isHovered && !isExpanded ? 0.68 : 1.0)
        .onHover { hovering in
            if hovering {
                store.hoveredAppId = app.appId
            } else if store.hoveredAppId == app.appId {
                store.hoveredAppId = nil
            }
        }
    }

    private var rowBackground: Color {
        if isExpanded {
            return Theme.surfaceContainer
        } else if isHovered {
            return Theme.surfaceContainer.opacity(0.9)
        } else {
            return Theme.surfaceContainer.opacity(0.55)
        }
    }

    private var headerRow: some View {
        HStack(spacing: 10) {
            appIconView
                .frame(width: 28, height: 28)

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(app.name)
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundColor(Theme.onSurface)
                        .lineLimit(1)

                    if app.isBlocked {
                        badgeView(text: L10n.badgeBlocked(store.lang), bg: Theme.blockedContainer, fg: Theme.onBlockedContainer)
                    } else if isStagedPreset {
                        badgeView(text: L10n.badgePreset(store.lang), bg: Theme.electricBlue.opacity(0.18), fg: Theme.electricBlue)
                    } else if let text = limitBadgeText {
                        badgeView(
                            text: text,
                            bg: Theme.throttledContainer,
                            fg: Theme.onThrottledContainer
                        )
                    }
                }

                if isStagedPreset {
                    Text(L10n.presetHint(store.lang))
                        .font(.system(size: 11, weight: .medium))
                        .foregroundColor(Theme.onSurfaceVariant)
                        .lineLimit(1)
                } else if app.isBlocked {
                    Text(SpeedFormatter.formatDisplayRate(0, unit: speedUnit, threshold: store.menuBarNoiseThreshold))
                        .font(.system(size: 11, weight: .medium, design: .monospaced))
                        .monospacedDigit()
                        .foregroundColor(Theme.onSurfaceVariant)
                } else {
                    let appRx = store.displayRxBps(for: app)
                    let appTx = store.displayTxBps(for: app)
                    Text("↓ \(SpeedFormatter.formatDisplayRate(appRx, unit: speedUnit, threshold: store.menuBarNoiseThreshold)) · ↑ \(SpeedFormatter.formatDisplayRate(appTx, unit: speedUnit, threshold: store.menuBarNoiseThreshold))")
                        .font(.system(size: 11, weight: .medium, design: .monospaced))
                        .monospacedDigit()
                        .foregroundColor(Theme.onSurfaceVariant)
                }
            }

            Spacer(minLength: 4)

            if app.isBlocked && !isHovered && !isExpanded {
                Image(systemName: "nosign")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundColor(Theme.coralRed)
            } else if isHovered || isExpanded {
                quickActionButtons
            }

            Image(systemName: "chevron.down")
                .font(.system(size: 11, weight: .semibold))
                .foregroundColor(Theme.onSurfaceVariant)
                .rotationEffect(.degrees(isExpanded ? 180 : 0))
                .animation(.easeOut(duration: 0.18), value: isExpanded)
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .contentShape(Rectangle())
        .onTapGesture {
            onToggleExpand()
        }
    }

    private var quickActionButtons: some View {
        HStack(spacing: 4) {
            Button {
                if !isExpanded {
                    onToggleExpand()
                } else {
                    store.toggleLimitEditor(
                        appId: app.appId,
                        direction: .download,
                        currentBps: app.rule?.downloadLimitBps
                    )
                }
            } label: {
                Image(systemName: "speedometer")
                    .font(.system(size: 12.5))
                    .foregroundColor(app.isLimited ? Theme.amberThrottle : Theme.onSurfaceVariant)
                    .frame(width: 24, height: 24)
                    .background(Theme.surfaceContainerHighest.opacity(0.8))
                    .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
            }
            .buttonStyle(.plain)
            .help(L10n.helpThrottleApp(app.name, store.lang))

            Button {
                onApplyRule(app.rule?.downloadLimitBps, app.rule?.uploadLimitBps, !app.isBlocked)
            } label: {
                Image(systemName: "nosign")
                    .font(.system(size: 12.5))
                    .foregroundColor(app.isBlocked ? Theme.coralRed : Theme.onSurfaceVariant)
                    .frame(width: 24, height: 24)
                    .background(Theme.surfaceContainerHighest.opacity(0.8))
                    .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
            }
            .buttonStyle(.plain)
            .help(app.isBlocked ? L10n.helpUnblockApp(app.name, store.lang) : L10n.helpBlockApp(app.name, store.lang))
        }
    }

    @ViewBuilder
    private func limitSection(direction: LimitDirection) -> some View {
        let isDownload = (direction == .download)
        let title = isDownload ? L10n.downloadLimit(store.lang) : L10n.uploadLimit(store.lang)
        let savedLimit = isDownload ? app.rule?.downloadLimitBps : app.rule?.uploadLimitBps
        let currentDraft = isDownload ? store.draftDlSlider[app.appId] : store.draftUlSlider[app.appId]
        let previewLimit: UInt64? = currentDraft.map { ThrottleScale.bpsFromSlider($0, unit: speedUnit) } ?? savedLimit
        let sliderVal = currentDraft ?? ThrottleScale.sliderFromBps(savedLimit, unit: speedUnit)
        let sliderBinding = isDownload ? dlSliderBinding : ulSliderBinding
        let defaultAccent = isDownload ? Theme.electricBlue : Theme.emeraldGreen
        let isEditorOpen = store.activeLimitEditor == LimitEditorTarget(appId: app.appId, direction: direction)

        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Text(title)
                    .font(.system(size: 11, weight: .medium))
                    .foregroundColor(Theme.onSurfaceVariant)

                Spacer()

                Button {
                    withAnimation(.easeOut(duration: 0.14)) {
                        store.toggleLimitEditor(appId: app.appId, direction: direction, currentBps: savedLimit)
                    }
                } label: {
                    HStack(spacing: 4) {
                        Text(previewLimit.map { SpeedFormatter.formatRate($0, unit: speedUnit) } ?? L10n.unlimited(store.lang))
                            .font(.system(size: 11, weight: .semibold, design: .monospaced))
                            .monospacedDigit()
                        Image(systemName: isEditorOpen ? "chevron.up" : "chevron.down")
                            .font(.system(size: 8.5, weight: .bold))
                    }
                    .padding(.horizontal, 7)
                    .padding(.vertical, 3)
                    .background(
                        isEditorOpen
                            ? Theme.surfaceContainerHighest
                            : (previewLimit == nil ? Theme.surfaceContainerHigh : Theme.throttledContainer)
                    )
                    .foregroundColor(
                        previewLimit == nil
                            ? defaultAccent
                            : (isEditorOpen ? Theme.amberThrottle : Theme.onThrottledContainer)
                    )
                    .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                            .stroke(
                                isEditorOpen
                                    ? Theme.amberThrottle.opacity(0.65)
                                    : (previewLimit == nil ? Theme.outlineVariant.opacity(0.55) : Theme.amberThrottle.opacity(0.35)),
                                lineWidth: 1
                            )
                    )
                }
                .buttonStyle(.plain)
                .help(L10n.helpCustomLimit(isDownload: isDownload, store.lang))

                Button {
                    if isDownload {
                        store.draftDlSlider.removeValue(forKey: app.appId)
                        onApplyRule(nil, app.rule?.uploadLimitBps, false)
                    } else {
                        store.draftUlSlider.removeValue(forKey: app.appId)
                        onApplyRule(app.rule?.downloadLimitBps, nil, false)
                    }
                    if isEditorOpen {
                        store.closeLimitEditor()
                    }
                } label: {
                    Text("∞")
                        .font(.system(size: 11.5, weight: .bold, design: .monospaced))
                        .frame(width: 22, height: 21)
                        .background(savedLimit != nil ? Theme.surfaceContainerHighest : Theme.surfaceContainerHigh.opacity(0.6))
                        .foregroundColor(savedLimit != nil ? defaultAccent : Theme.onSurfaceVariant.opacity(0.45))
                        .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .stroke(Theme.outlineVariant.opacity(savedLimit != nil ? 0.65 : 0.35), lineWidth: 1)
                        )
                }
                .buttonStyle(.plain)
                .disabled(savedLimit == nil && currentDraft == nil)
                .help(L10n.helpClearLimit(isDownload: isDownload, store.lang))
            }

            Slider(value: sliderBinding, in: 0...1) { editing in
                if !editing {
                    let val: Double
                    if isDownload {
                        val = store.draftDlSlider.removeValue(forKey: app.appId) ?? sliderVal
                    } else {
                        val = store.draftUlSlider.removeValue(forKey: app.appId) ?? sliderVal
                    }
                    let targetBps = ThrottleScale.bpsFromSlider(val, unit: speedUnit)
                    if isDownload {
                        onApplyRule(targetBps, app.rule?.uploadLimitBps, false)
                    } else {
                        onApplyRule(app.rule?.downloadLimitBps, targetBps, false)
                    }
                }
            }
            .tint(previewLimit == nil ? defaultAccent : Theme.amberThrottle)

            if isEditorOpen {
                customLimitEditor(direction: direction)
            }
        }
    }

    @ViewBuilder
    private func customLimitEditor(direction: LimitDirection) -> some View {
        let isDownload = (direction == .download)
        let validation = ThrottleScale.validateCustomInput(
            store.customLimitInput,
            inputUnit: store.customLimitUnit,
            speedUnit: speedUnit
        )
        let parsedCustom: UInt64? = {
            if case .valid(let bps) = validation { return bps }
            return nil
        }()
        let limitWarning: String? = {
            if case .exceedsMax(let maxLabel) = validation {
                return L10n.dummynetMaxLimit(maxLabel, store.lang)
            }
            return nil
        }()

        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 5) {
                TextField(L10n.customPlaceholder(store.lang), text: $store.customLimitInput)
                    .textFieldStyle(.plain)
                    .font(.system(size: 11, weight: .medium, design: .monospaced))
                    .foregroundColor(Theme.onSurface)
                    .padding(.horizontal, 7)
                    .frame(height: 24)
                    .background(Theme.surfaceLowest)
                    .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 4, style: .continuous)
                            .stroke(
                                limitWarning != nil ? Theme.amberThrottle.opacity(0.75) : Theme.outlineVariant.opacity(0.55),
                                lineWidth: 1
                            )
                    )
                    .onSubmit {
                        if let bps = parsedCustom {
                            applyCustomLimit(bps: bps, isDownload: isDownload)
                        }
                    }

                HStack(spacing: 2) {
                    ForEach(CustomInputUnit.allCases) { inputUnit in
                        let selected = (store.customLimitUnit == inputUnit)
                        Button {
                            store.customLimitUnit = inputUnit
                        } label: {
                            Text(inputUnit.label(for: speedUnit))
                                .font(.system(size: 10, weight: .semibold, design: .monospaced))
                                .padding(.horizontal, 6)
                                .padding(.vertical, 3.5)
                                .background(selected ? Theme.surfaceContainerHighest : Color.clear)
                                .foregroundColor(selected ? Theme.onSurface : Theme.onSurfaceVariant)
                                .clipShape(RoundedRectangle(cornerRadius: 3.5, style: .continuous))
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(2)
                .background(Theme.surfaceLowest)
                .clipShape(RoundedRectangle(cornerRadius: 4.5, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 4.5, style: .continuous)
                        .stroke(Theme.outlineVariant.opacity(0.5), lineWidth: 1)
                )

                Button {
                    if let bps = parsedCustom {
                        applyCustomLimit(bps: bps, isDownload: isDownload)
                    }
                } label: {
                    Text(L10n.setButton(store.lang))
                        .font(.system(size: 10.5, weight: .semibold))
                        .padding(.horizontal, 9)
                        .frame(height: 24)
                        .background(parsedCustom != nil ? Theme.throttledContainer : Theme.surfaceContainerHigh)
                        .foregroundColor(parsedCustom != nil ? Theme.onThrottledContainer : Theme.onSurfaceVariant.opacity(0.45))
                        .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 4, style: .continuous)
                                .stroke(
                                    parsedCustom != nil ? Theme.amberThrottle.opacity(0.45) : Theme.outlineVariant.opacity(0.4),
                                    lineWidth: 1
                                )
                        )
                }
                .buttonStyle(.plain)
                .disabled(parsedCustom == nil)
            }

            if let warning = limitWarning {
                HStack(spacing: 4) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 9))
                    Text(warning)
                        .font(.system(size: 10, weight: .medium))
                }
                .foregroundColor(Theme.amberThrottle)
            }
        }
        .padding(7)
        .background(Theme.surfaceContainer.opacity(0.8))
        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: 6, style: .continuous)
                .stroke(Theme.outlineVariant.opacity(0.45), lineWidth: 1)
        )
    }

    private func applyCustomLimit(bps: UInt64, isDownload: Bool) {
        if isDownload {
            store.draftDlSlider.removeValue(forKey: app.appId)
            onApplyRule(bps, app.rule?.uploadLimitBps, false)
        } else {
            store.draftUlSlider.removeValue(forKey: app.appId)
            onApplyRule(app.rule?.downloadLimitBps, bps, false)
        }
        store.closeLimitEditor()
    }

    private var blockActionSection: some View {
        HStack {
            Text(shaperAvailable ? L10n.dropAllPackets(app.name, store.lang) : L10n.requiresDaemonInSettings(store.lang))
                .font(.system(size: 11.5))
                .foregroundColor(Theme.onSurfaceVariant)
                .lineLimit(1)
            Spacer()
            Button {
                onApplyRule(app.rule?.downloadLimitBps, app.rule?.uploadLimitBps, !app.isBlocked)
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: app.isBlocked ? "checkmark.shield" : "nosign")
                        .font(.system(size: 11, weight: .semibold))
                    Text(app.isBlocked ? L10n.unblockButton(store.lang) : L10n.blockNetworkButton(store.lang))
                        .font(.system(size: 11, weight: .medium))
                }
                .padding(.horizontal, 9)
                .padding(.vertical, 5)
                .background(app.isBlocked ? Theme.surfaceContainerHighest : Theme.blockedContainer.opacity(0.85))
                .foregroundColor(app.isBlocked ? Theme.onSurface : Theme.onBlockedContainer)
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .stroke(app.isBlocked ? Theme.outlineVariant : Theme.coralRed.opacity(0.35), lineWidth: 1)
                )
            }
            .buttonStyle(.plain)
        }
    }

    @ViewBuilder
    private var appIconView: some View {
        if let path = app.bundlePath, FileManager.default.fileExists(atPath: path) {
            Image(nsImage: NSWorkspace.shared.icon(forFile: path))
                .resizable()
                .interpolation(.high)
                .aspectRatio(contentMode: .fit)
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
        } else {
            ZStack {
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(Theme.surfaceContainerHigh)
                    .overlay(
                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .stroke(Theme.outlineVariant.opacity(0.5), lineWidth: 1)
                    )
                Text(">_")
                    .font(.system(size: 10.5, weight: .semibold, design: .monospaced))
                    .foregroundColor(Theme.emeraldGreen)
            }
        }
    }

    private var limitBadgeText: String? {
        guard let rule = app.rule, !rule.blocked else { return nil }
        var parts: [String] = []
        if let dl = rule.downloadLimitBps {
            parts.append("↓ \(SpeedFormatter.formatLimitBadgeRate(dl, unit: speedUnit))")
        }
        if let ul = rule.uploadLimitBps {
            parts.append("↑ \(SpeedFormatter.formatLimitBadgeRate(ul, unit: speedUnit))")
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private func badgeView(text: String, bg: Color, fg: Color) -> some View {
        Text(text)
            .font(.system(size: 10, weight: .semibold, design: .monospaced))
            .monospacedDigit()
            .lineLimit(1)
            .fixedSize(horizontal: true, vertical: false)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(bg)
            .foregroundColor(fg)
            .clipShape(Capsule())
    }
}
