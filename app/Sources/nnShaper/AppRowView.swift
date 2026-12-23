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
                VStack(alignment: .leading, spacing: 10) {
                    limitSection(direction: .download)
                    limitSection(direction: .upload)
                    Divider().background(Theme.outlineVariant.opacity(0.4))
                    blockActionSection
                    if app.rule != nil || isStagedPreset {
                        HStack {
                            Spacer()
                            Button {
                                store.draftDlSlider.removeValue(forKey: app.appId)
                                store.draftUlSlider.removeValue(forKey: app.appId)
                                if store.activeLimitEditor?.appId == app.appId {
                                    store.closeLimitEditor()
                                }
                                onApplyRule(nil, nil, false)
                            } label: {
                                Text(L10n.clearRule(store.lang))
                                    .font(.system(size: 11, weight: .medium))
                                    .padding(.horizontal, 10)
                                    .padding(.vertical, 4)
                                    .background(Theme.surfaceContainerHigh)
                                    .foregroundColor(Theme.coralRed)
                                    .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                                            .stroke(Theme.outlineVariant.opacity(0.65), lineWidth: 1)
                                    )
                            }
                            .buttonStyle(.plain)
                        }
                    }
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
                } else {
                    let appRx = store.displayRxBps(for: app)
                    let appTx = store.displayTxBps(for: app)
                    Text("↓ \(SpeedFormatter.formatRate(appRx, unit: speedUnit)) · ↑ \(SpeedFormatter.formatRate(appTx, unit: speedUnit))")
                        .font(.system(size: 11, weight: .medium, design: .monospaced))
                        .monospacedDigit()
                        .foregroundColor(Theme.onSurfaceVariant)
                }
            }

            Spacer(minLength: 4)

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

        let inputBinding = Binding<String>(
            get: { store.customLimitInput },
            set: { newVal in
                store.customLimitInput = newVal
                store.customLimitError = nil
            }
        )

        let inputBorderColor: Color = {
            switch store.customLimitError {
            case .invalid:
                return Theme.coralRed
            case .exceedsMax:
                return Theme.amberThrottle
            case nil:
                return Theme.electricBlue
            }
        }()

        VStack(alignment: .leading, spacing: 5) {
            HStack(spacing: 6) {
                Text(title)
                    .font(.system(size: 11, weight: .medium))
                    .foregroundColor(Theme.onSurfaceVariant)

                Spacer()

                if isEditorOpen {
                    HStack(spacing: 4) {
                        TextField(
                            speedUnit == .bytesPerSec ? "e.g. 2MB" : "e.g. 10Mbps",
                            text: inputBinding
                        )
                        .textFieldStyle(.plain)
                        .font(.system(size: 11, weight: .medium, design: .monospaced))
                        .foregroundColor(Theme.onSurface)
                        .padding(.horizontal, 6)
                        .frame(width: 90, height: 22)
                        .background(Theme.surfaceLowest)
                        .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 4, style: .continuous)
                                .stroke(inputBorderColor, lineWidth: 1)
                        )
                        .onSubmit {
                            submitCustomLimit(isDownload: isDownload)
                        }
                        .onExitCommand {
                            store.closeLimitEditor()
                        }

                        Button {
                            submitCustomLimit(isDownload: isDownload)
                        } label: {
                            Text("OK")
                                .font(.system(size: 10.5, weight: .semibold))
                                .padding(.horizontal, 7)
                                .frame(height: 22)
                                .background(Theme.electricBlue)
                                .foregroundColor(.white)
                                .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                        }
                        .buttonStyle(.plain)
                    }
                } else {
                    Button {
                        withAnimation(.easeOut(duration: 0.14)) {
                            store.toggleLimitEditor(
                                appId: app.appId,
                                direction: direction,
                                currentBps: previewLimit
                            )
                        }
                    } label: {
                        Text(previewLimit.map { SpeedFormatter.formatLimitBadgeRate($0, unit: speedUnit) } ?? L10n.unlimited(store.lang))
                            .font(.system(size: 11, weight: .semibold, design: .monospaced))
                            .monospacedDigit()
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2.5)
                            .background(previewLimit == nil ? Theme.surfaceContainerHigh : Theme.throttledContainer)
                            .foregroundColor(previewLimit == nil ? defaultAccent : Theme.onThrottledContainer)
                            .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 5, style: .continuous)
                                    .stroke(
                                        previewLimit == nil ? Theme.outlineVariant.opacity(0.55) : Theme.amberThrottle.opacity(0.35),
                                        lineWidth: 1
                                    )
                            )
                    }
                    .buttonStyle(.plain)
                    .help(L10n.helpCustomLimit(isDownload: isDownload, store.lang))
                }
            }

            if isEditorOpen, case .exceedsMax(let maxLabel) = store.customLimitError {
                HStack(spacing: 4) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .font(.system(size: 9))
                    Text(L10n.dummynetMaxLimit(maxLabel, store.lang))
                        .font(.system(size: 10, weight: .medium))
                }
                .foregroundColor(Theme.amberThrottle)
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
            .tint(defaultAccent)

            HStack(spacing: 4) {
                ForEach(ThrottleScale.presetOptions(for: speedUnit)) { preset in
                    let isSelected = !app.isBlocked && savedLimit == preset.bps
                    Button {
                        if isDownload {
                            store.draftDlSlider.removeValue(forKey: app.appId)
                        } else {
                            store.draftUlSlider.removeValue(forKey: app.appId)
                        }
                        if isEditorOpen {
                            store.closeLimitEditor()
                        }
                        if isDownload {
                            onApplyRule(preset.bps, app.rule?.uploadLimitBps, false)
                        } else {
                            onApplyRule(app.rule?.downloadLimitBps, preset.bps, false)
                        }
                    } label: {
                        Text(preset.label)
                            .font(.system(size: 10, weight: .medium, design: .monospaced))
                            .monospacedDigit()
                            .lineLimit(1)
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, 3)
                            .background(isSelected ? Theme.electricBlue.opacity(0.16) : Theme.surfaceContainer)
                            .foregroundColor(isSelected ? Theme.onSurface : Theme.onSurfaceVariant)
                            .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                            .overlay(
                                RoundedRectangle(cornerRadius: 4, style: .continuous)
                                    .stroke(
                                        isSelected ? Theme.electricBlue : Theme.outlineVariant.opacity(0.55),
                                        lineWidth: 1
                                    )
                            )
                    }
                    .buttonStyle(.plain)
                }
            }
        }
    }

    private func submitCustomLimit(isDownload: Bool) {
        switch ThrottleScale.parseCustomRateInput(store.customLimitInput, speedUnit: speedUnit) {
        case .valid(let bps):
            applyCustomLimit(bps: bps, isDownload: isDownload)
        case .unlimited:
            applyCustomLimit(bps: nil, isDownload: isDownload)
        case .invalid:
            store.customLimitError = .invalid
        case .exceedsMax(let maxLabel):
            store.customLimitError = .exceedsMax(maxLabel)
        }
    }

    private func applyCustomLimit(bps: UInt64?, isDownload: Bool) {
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
        let protection = AppBlockGuard.protection(for: app.appId)
        let isConfirming = (store.pendingBlockConfirmAppId == app.appId && !app.isBlocked)
        let desc: String = {
            if protection == .selfApp {
                return L10n.blockSelfDisabled(store.lang)
            }
            return shaperAvailable ? L10n.blockNetworkDesc(store.lang) : L10n.requiresDaemonInSettings(store.lang)
        }()

        return VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 8) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(L10n.blockNetwork(store.lang))
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundColor(Theme.onSurface)
                    Text(desc)
                        .font(.system(size: 10.5))
                        .foregroundColor(Theme.onSurfaceVariant)
                        .lineLimit(1)
                }
                Spacer()
                Toggle(
                    "",
                    isOn: Binding(
                        get: { app.isBlocked },
                        set: { blocked in
                            if blocked && protection == .critical && !app.isBlocked {
                                store.pendingBlockConfirmAppId = app.appId
                                return
                            }
                            if store.pendingBlockConfirmAppId == app.appId {
                                store.pendingBlockConfirmAppId = nil
                            }
                            onApplyRule(app.rule?.downloadLimitBps, app.rule?.uploadLimitBps, blocked)
                        }
                    )
                )
                .toggleStyle(.switch)
                .controlSize(.mini)
                .labelsHidden()
                .tint(Theme.coralRed)
                .disabled(protection == .selfApp)
            }

            if isConfirming {
                VStack(alignment: .leading, spacing: 8) {
                    HStack(alignment: .top, spacing: 6) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .font(.system(size: 10.5))
                            .foregroundColor(Theme.amberThrottle)
                            .padding(.top, 1)
                        Text(L10n.criticalBlockWarn(app.name, store.lang))
                            .font(.system(size: 10.5))
                            .foregroundColor(Theme.amberThrottle)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                    HStack(spacing: 6) {
                        Spacer()
                        Button {
                            store.pendingBlockConfirmAppId = nil
                        } label: {
                            Text(L10n.cancel(store.lang))
                                .font(.system(size: 10.5, weight: .medium))
                                .padding(.horizontal, 9)
                                .padding(.vertical, 3.5)
                                .background(Theme.surfaceContainerHigh)
                                .foregroundColor(Theme.onSurfaceVariant)
                                .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                                        .stroke(Theme.outlineVariant.opacity(0.65), lineWidth: 1)
                                )
                        }
                        .buttonStyle(.plain)

                        Button {
                            store.pendingBlockConfirmAppId = nil
                            onApplyRule(app.rule?.downloadLimitBps, app.rule?.uploadLimitBps, true)
                        } label: {
                            Text(L10n.blockAnyway(store.lang))
                                .font(.system(size: 10.5, weight: .semibold))
                                .padding(.horizontal, 9)
                                .padding(.vertical, 3.5)
                                .background(Theme.coralRed.opacity(0.18))
                                .foregroundColor(Theme.coralRed)
                                .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                                        .stroke(Theme.coralRed.opacity(0.45), lineWidth: 1)
                                )
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(8)
                .background(Theme.amberThrottle.opacity(0.12))
                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                        .stroke(Theme.amberThrottle.opacity(0.35), lineWidth: 1)
                )
            }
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
