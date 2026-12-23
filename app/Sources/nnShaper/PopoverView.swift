import AppKit
import SwiftUI

struct PopoverView: View {
    @ObservedObject var store: AppStore
    var onAddApp: () -> Void
    var onOpenStats: () -> Void
    var onOpenSettings: () -> Void
    var onQuit: () -> Void

    private var canAddRule: Bool {
        store.isDaemonConnected && store.snapshot.shaperAvailable
    }

    var body: some View {
        VStack(spacing: 0) {
            // 1. Header Bar
            headerBar

            Divider().background(Theme.outlineVariant.opacity(0.4))

            // 2. Global Speed Overview Card
            globalSpeedCard
                .padding(.horizontal, 12)
                .padding(.top, 12)

            // 3. Filter Row
            filterRow
                .padding(.horizontal, 12)
                .padding(.top, 12)
                .padding(.bottom, 8)

            // 4. Per-App Traffic & Control List
            appListSection

            Divider().background(Theme.outlineVariant.opacity(0.4))

            // 5. Compact Footer
            footerBar
        }
        .frame(width: Theme.panelWidth)
        .fixedSize(horizontal: false, vertical: true)
        .background(VisualEffectBackground(material: .popover, blendingMode: .behindWindow))
    }

    private var headerBar: some View {
        HStack(spacing: 8) {
            // App Icon (fallback to DualArrowMark when running outside .app bundle)
            if let appIcon = Theme.bundledAppIcon {
                Image(nsImage: appIcon)
                    .resizable()
                    .interpolation(.high)
                    .antialiased(true)
                    .aspectRatio(contentMode: .fit)
                    .frame(width: 34, height: 34)
            } else {
                ZStack {
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .fill(Theme.surfaceContainerHigh)
                        .overlay(
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .stroke(Theme.outlineVariant.opacity(0.6), lineWidth: 1)
                        )
                    DualArrowMark(upColor: Theme.emeraldGreen, downColor: Theme.electricBlue, showDivider: true)
                        .frame(width: 16, height: 16)
                }
                .frame(width: 28, height: 28)
            }

            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text("nnShaper")
                        .font(.system(size: 15, weight: .semibold))
                        .foregroundColor(Theme.onSurface)

                    Text(store.snapshot.primaryInterface)
                        .font(.system(size: 10, weight: .semibold, design: .monospaced))
                        .padding(.horizontal, 5)
                        .padding(.vertical, 1.5)
                        .background(Theme.surfaceContainerHigh)
                        .foregroundColor(Theme.onSurfaceVariant)
                        .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 4, style: .continuous)
                                .stroke(Theme.outlineVariant.opacity(0.5), lineWidth: 1)
                        )
                }

                statusPill
            }

            Spacer()

            HStack(spacing: 4) {
                // Master Power Toggle
                Toggle(
                    "",
                    isOn: Binding(
                        get: { store.isDaemonConnected && store.snapshot.shaperEnabled },
                        set: { _ in store.toggleMasterShaper() }
                    )
                )
                .toggleStyle(.switch)
                .controlSize(.mini)
                .labelsHidden()
                .tint(Theme.emeraldGreen)
                .help(store.isDaemonConnected ? L10n.helpToggleShaper(store.lang) : L10n.helpInstallDaemonForShaping(store.lang))
                .padding(.trailing, 2)

                // Pin Popover Toggle
                Button {
                    store.togglePopoverPinned()
                } label: {
                    Image(systemName: store.isPopoverPinned ? "pin.fill" : "pin")
                        .font(.system(size: 13, weight: .medium))
                        .foregroundColor(store.isPopoverPinned ? Theme.electricBlue : Theme.onSurfaceVariant)
                        .frame(width: 26, height: 26)
                        .background(
                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .fill(store.isPopoverPinned ? Theme.electricBlue.opacity(0.16) : Color.clear)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .stroke(store.isPopoverPinned ? Theme.electricBlue.opacity(0.45) : Color.clear, lineWidth: 1)
                        )
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(store.isPopoverPinned ? L10n.helpUnpinPanel(store.lang) : L10n.helpPinPanel(store.lang))

                // Traffic Statistics Window
                Button(action: onOpenStats) {
                    Image(systemName: "chart.bar")
                        .font(.system(size: 13.5, weight: .medium))
                        .foregroundColor(Theme.onSurfaceVariant)
                        .frame(width: 26, height: 26)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(L10n.helpOpenStats(store.lang))

                // Settings Gear
                Button(action: onOpenSettings) {
                    Image(systemName: "gearshape")
                        .font(.system(size: 14, weight: .medium))
                        .foregroundColor(Theme.onSurfaceVariant)
                        .frame(width: 26, height: 26)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(L10n.helpOpenSettings(store.lang))
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 12)
        .padding(.bottom, 10)
    }

    @ViewBuilder
    private var statusPill: some View {
        if store.isDaemonConnected && store.snapshot.shaperAvailable {
            let active = store.snapshot.shaperEnabled
            HStack(spacing: 4) {
                Circle()
                    .fill(active ? Theme.emeraldGreen : Theme.outline)
                    .frame(width: 6, height: 6)
                Text(active ? L10n.statusShaperActive(store.lang) : L10n.statusShaperPaused(store.lang))
                    .font(.system(size: 11, weight: .medium))
                    .foregroundColor(active ? Theme.emeraldGreen : Theme.onSurfaceVariant)
            }
        } else {
            Button(action: onOpenSettings) {
                HStack(spacing: 4) {
                    Circle()
                        .fill(Theme.amberThrottle)
                        .frame(width: 6, height: 6)
                    Text(L10n.statusMonitorOnly(store.lang))
                        .font(.system(size: 11, weight: .medium))
                        .foregroundColor(Theme.amberThrottle)
                }
            }
            .buttonStyle(.plain)
            .help(L10n.helpInstallDaemonDetail(store.lang))
        }
    }

    private var globalSpeedCard: some View {
        VStack(spacing: 10) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 5) {
                        Circle().fill(Theme.electricBlue).frame(width: 6, height: 6)
                        Text(L10n.download(store.lang))
                            .font(.system(size: 11, weight: .medium))
                            .foregroundColor(Theme.onSurfaceVariant)
                    }
                    Text("↓ \(SpeedFormatter.formatRate(store.snapshot.globalRxBps, unit: store.speedUnit))")
                        .font(.system(size: 19, weight: .semibold, design: .monospaced))
                        .monospacedDigit()
                        .foregroundColor(Theme.electricBlue)
                }

                Spacer()

                VStack(alignment: .trailing, spacing: 2) {
                    HStack(spacing: 5) {
                        Circle().fill(Theme.emeraldGreen).frame(width: 6, height: 6)
                        Text(L10n.upload(store.lang))
                            .font(.system(size: 11, weight: .medium))
                            .foregroundColor(Theme.onSurfaceVariant)
                    }
                    Text("↑ \(SpeedFormatter.formatRate(store.snapshot.globalTxBps, unit: store.speedUnit))")
                        .font(.system(size: 19, weight: .semibold, design: .monospaced))
                        .monospacedDigit()
                        .foregroundColor(Theme.emeraldGreen)
                }
            }

            SparklineView(history: store.snapshot.history, lang: store.lang)

            Divider().background(Theme.outlineVariant.opacity(0.4))

            globalLimitTrigger

            if store.isGlobalLimitExpanded {
                VStack(alignment: .leading, spacing: 10) {
                    globalLimitSection(direction: .download)
                    globalLimitSection(direction: .upload)
                    if store.snapshot.globalRule?.hasActiveLimit == true {
                        HStack {
                            Spacer()
                            Button {
                                store.draftDlSlider.removeValue(forKey: AppStore.globalRuleEditorKey)
                                store.draftUlSlider.removeValue(forKey: AppStore.globalRuleEditorKey)
                                if store.activeLimitEditor?.appId == AppStore.globalRuleEditorKey {
                                    store.closeLimitEditor()
                                }
                                store.setGlobalRule(downloadLimitBps: nil, uploadLimitBps: nil)
                            } label: {
                                Text(L10n.clearGlobalLimit(store.lang))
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
                .padding(.top, 2)
            }
        }
        .padding(12)
        .background(Theme.surfaceContainer)
        .clipShape(RoundedRectangle(cornerRadius: Theme.radiusCard, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: Theme.radiusCard, style: .continuous)
                .stroke(Theme.outlineVariant.opacity(0.55), lineWidth: 1)
        )
    }

    private var globalLimitBadgeText: String? {
        guard let rule = store.snapshot.globalRule else { return nil }
        var parts: [String] = []
        if let dl = rule.downloadLimitBps {
            parts.append("↓ \(SpeedFormatter.formatLimitBadgeRate(dl, unit: store.speedUnit))")
        }
        if let ul = rule.uploadLimitBps {
            parts.append("↑ \(SpeedFormatter.formatLimitBadgeRate(ul, unit: store.speedUnit))")
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private var globalLimitTrigger: some View {
        Button {
            withAnimation(.easeOut(duration: 0.18)) {
                store.isGlobalLimitExpanded.toggle()
            }
        } label: {
            HStack(spacing: 6) {
                Image(systemName: "gauge")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundColor(Theme.onSurfaceVariant)

                Text(L10n.globalLimit(store.lang))
                    .font(.system(size: 11, weight: .medium))
                    .foregroundColor(Theme.onSurfaceVariant)

                Spacer(minLength: 4)

                if let badgeText = globalLimitBadgeText {
                    Text(badgeText)
                        .font(.system(size: 10, weight: .semibold, design: .monospaced))
                        .monospacedDigit()
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(Theme.throttledContainer)
                        .foregroundColor(Theme.onThrottledContainer)
                        .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                        .opacity(store.snapshot.shaperEnabled ? 1.0 : 0.55)
                } else {
                    Text(L10n.unlimited(store.lang))
                        .font(.system(size: 10.5, weight: .medium, design: .monospaced))
                        .foregroundColor(Theme.onSurfaceVariant.opacity(0.75))
                }

                Image(systemName: "chevron.down")
                    .font(.system(size: 10, weight: .semibold))
                    .foregroundColor(Theme.onSurfaceVariant)
                    .rotationEffect(.degrees(store.isGlobalLimitExpanded ? 180 : 0))
                    .animation(.easeOut(duration: 0.18), value: store.isGlobalLimitExpanded)
            }
            .padding(.top, 2)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(L10n.helpGlobalLimit(store.lang))
    }

    @ViewBuilder
    private func globalLimitSection(direction: LimitDirection) -> some View {
        let key = AppStore.globalRuleEditorKey
        let isDownload = (direction == .download)
        let title = isDownload ? L10n.downloadLimit(store.lang) : L10n.uploadLimit(store.lang)
        let savedLimit = isDownload ? store.snapshot.globalRule?.downloadLimitBps : store.snapshot.globalRule?.uploadLimitBps
        let currentDraft = isDownload ? store.draftDlSlider[key] : store.draftUlSlider[key]
        let previewLimit: UInt64? = currentDraft.map { ThrottleScale.bpsFromSlider($0, unit: store.speedUnit) } ?? savedLimit
        let sliderVal = currentDraft ?? ThrottleScale.sliderFromBps(savedLimit, unit: store.speedUnit)
        let defaultAccent = isDownload ? Theme.electricBlue : Theme.emeraldGreen
        let isEditorOpen = store.activeLimitEditor == LimitEditorTarget(appId: key, direction: direction)

        let sliderBinding = Binding<Double>(
            get: {
                if isDownload {
                    return store.draftDlSlider[key] ?? ThrottleScale.sliderFromBps(store.snapshot.globalRule?.downloadLimitBps, unit: store.speedUnit)
                } else {
                    return store.draftUlSlider[key] ?? ThrottleScale.sliderFromBps(store.snapshot.globalRule?.uploadLimitBps, unit: store.speedUnit)
                }
            },
            set: { newVal in
                if isDownload {
                    store.draftDlSlider[key] = newVal
                } else {
                    store.draftUlSlider[key] = newVal
                }
            }
        )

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
                            store.speedUnit == .bytesPerSec ? "e.g. 2MB" : "e.g. 10Mbps",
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
                            submitGlobalCustomLimit(isDownload: isDownload)
                        }
                        .onExitCommand {
                            store.closeLimitEditor()
                        }

                        Button {
                            submitGlobalCustomLimit(isDownload: isDownload)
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
                                appId: key,
                                direction: direction,
                                currentBps: previewLimit
                            )
                        }
                    } label: {
                        Text(previewLimit.map { SpeedFormatter.formatLimitBadgeRate($0, unit: store.speedUnit) } ?? L10n.unlimited(store.lang))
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
                        val = store.draftDlSlider.removeValue(forKey: key) ?? sliderVal
                    } else {
                        val = store.draftUlSlider.removeValue(forKey: key) ?? sliderVal
                    }
                    let targetBps = ThrottleScale.bpsFromSlider(val, unit: store.speedUnit)
                    if isDownload {
                        store.setGlobalRule(downloadLimitBps: targetBps, uploadLimitBps: store.snapshot.globalRule?.uploadLimitBps)
                    } else {
                        store.setGlobalRule(downloadLimitBps: store.snapshot.globalRule?.downloadLimitBps, uploadLimitBps: targetBps)
                    }
                }
            }
            .tint(defaultAccent)

            HStack(spacing: 4) {
                ForEach(ThrottleScale.presetOptions(for: store.speedUnit)) { preset in
                    let isSelected = savedLimit == preset.bps
                    Button {
                        if isDownload {
                            store.draftDlSlider.removeValue(forKey: key)
                        } else {
                            store.draftUlSlider.removeValue(forKey: key)
                        }
                        if isEditorOpen {
                            store.closeLimitEditor()
                        }
                        if isDownload {
                            store.setGlobalRule(downloadLimitBps: preset.bps, uploadLimitBps: store.snapshot.globalRule?.uploadLimitBps)
                        } else {
                            store.setGlobalRule(downloadLimitBps: store.snapshot.globalRule?.downloadLimitBps, uploadLimitBps: preset.bps)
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

    private func submitGlobalCustomLimit(isDownload: Bool) {
        switch ThrottleScale.parseCustomRateInput(store.customLimitInput, speedUnit: store.speedUnit) {
        case .valid(let bps):
            applyGlobalCustomLimit(bps: bps, isDownload: isDownload)
        case .unlimited:
            applyGlobalCustomLimit(bps: nil, isDownload: isDownload)
        case .invalid:
            store.customLimitError = .invalid
        case .exceedsMax(let maxLabel):
            store.customLimitError = .exceedsMax(maxLabel)
        }
    }

    private func applyGlobalCustomLimit(bps: UInt64?, isDownload: Bool) {
        let key = AppStore.globalRuleEditorKey
        if isDownload {
            store.draftDlSlider.removeValue(forKey: key)
            store.setGlobalRule(downloadLimitBps: bps, uploadLimitBps: store.snapshot.globalRule?.uploadLimitBps)
        } else {
            store.draftUlSlider.removeValue(forKey: key)
            store.setGlobalRule(downloadLimitBps: store.snapshot.globalRule?.downloadLimitBps, uploadLimitBps: bps)
        }
        store.closeLimitEditor()
    }

    private var filterRow: some View {
        HStack(spacing: 6) {
            HStack(spacing: 2) {
                ForEach(AppFilterTab.allCases) { tab in
                    let isSelected = store.selectedFilter == tab
                    Button {
                        store.selectedFilter = tab
                    } label: {
                        Text(tab.title(in: store.lang))
                            .font(.system(size: 11, weight: .medium))
                            .lineLimit(1)
                            .fixedSize(horizontal: true, vertical: false)
                            .padding(.horizontal, 8)
                            .padding(.vertical, 4)
                            .background(isSelected ? Theme.surfaceContainerHighest : Color.clear)
                            .foregroundColor(isSelected ? Theme.onSurface : Theme.onSurfaceVariant)
                            .clipShape(RoundedRectangle(cornerRadius: 4, style: .continuous))
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(2)
            .fixedSize(horizontal: true, vertical: false)
            .background(Theme.surfaceLowest)
            .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .stroke(Theme.outlineVariant.opacity(0.55), lineWidth: 1)
            )
            .layoutPriority(1)

            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 11))
                    .foregroundColor(Theme.onSurfaceVariant)
                TextField(L10n.searchPlaceholder(store.lang), text: $store.searchText)
                    .textFieldStyle(.plain)
                    .font(.system(size: 12))
                    .foregroundColor(Theme.onSurface)
            }
            .padding(.horizontal, 8)
            .frame(minWidth: 0, maxWidth: .infinity)
            .frame(height: 26)
            .background(Theme.surfaceLowest)
            .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .stroke(Theme.outlineVariant.opacity(0.55), lineWidth: 1)
            )

            Button {
                if canAddRule {
                    onAddApp()
                } else {
                    store.daemonActionMessage = .requiresDaemon
                    onOpenSettings()
                }
            } label: {
                Image(systemName: "plus")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundColor(Theme.onSurfaceVariant)
                    .opacity(canAddRule ? 1.0 : 0.6)
                    .frame(width: 26, height: 26)
                    .background(Theme.surfaceLowest)
                    .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                    .overlay(
                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                            .stroke(Theme.outlineVariant.opacity(0.55), lineWidth: 1)
                    )
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(canAddRule ? L10n.helpAddAppRule(store.lang) : L10n.helpInstallDaemonToAdd(store.lang))
            .layoutPriority(1)
        }
    }

    private var appListSection: some View {
        let items = store.filteredApps
        return Group {
            if items.isEmpty {
                VStack(spacing: 8) {
                    Image(systemName: "waveform.path.ecg")
                        .font(.system(size: 20))
                        .foregroundColor(Theme.onSurfaceVariant.opacity(0.6))
                    Text(emptyMessage)
                        .font(.system(size: 12))
                        .foregroundColor(Theme.onSurfaceVariant)
                    if store.selectedFilter != .active && store.searchText.isEmpty {
                        Button {
                            if canAddRule {
                                onAddApp()
                            } else {
                                store.daemonActionMessage = .requiresDaemon
                                onOpenSettings()
                            }
                        } label: {
                            Label(L10n.addAppButton(store.lang), systemImage: "plus")
                                .font(.system(size: 11.5, weight: .medium))
                                .foregroundColor(Theme.electricBlue)
                                .padding(.horizontal, 10)
                                .padding(.vertical, 4)
                                .background(Theme.electricBlue.opacity(0.14))
                                .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 6, style: .continuous)
                                        .stroke(Theme.electricBlue.opacity(0.35), lineWidth: 1)
                                )
                        }
                        .buttonStyle(.plain)
                        .padding(.top, 2)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(spacing: 4) {
                            ForEach(items) { app in
                                AppRowView(
                                    store: store,
                                    app: app,
                                    speedUnit: store.speedUnit,
                                    isExpanded: store.expandedAppId == app.appId,
                                    shaperAvailable: store.isDaemonConnected && store.snapshot.shaperAvailable,
                                    onToggleExpand: {
                                        withAnimation(.easeOut(duration: 0.18)) {
                                            if store.expandedAppId == app.appId {
                                                store.expandedAppId = nil
                                            } else {
                                                store.expandedAppId = app.appId
                                            }
                                        }
                                    },
                                    onApplyRule: { dl, ul, blocked in
                                        store.setRule(
                                            appId: app.appId,
                                            downloadLimitBps: dl,
                                            uploadLimitBps: ul,
                                            blocked: blocked
                                        )
                                    }
                                )
                                .id(app.appId)
                            }
                        }
                        .padding(.horizontal, 12)
                        .padding(.bottom, 10)
                    }
                    .onChange(of: store.scrollFocusRequest) { req in
                        guard let req else { return }
                        withAnimation(.easeOut(duration: 0.16)) {
                            proxy.scrollTo(req.appId, anchor: .top)
                        }
                    }
                }
            }
        }
        .frame(height: store.maxAppListHeight)
        .onHover { hovering in
            store.setAppListHovering(hovering)
        }
    }

    private var emptyMessage: String {
        if !store.searchText.isEmpty {
            return L10n.noMatchingApps(store.searchText, store.lang)
        }
        switch store.selectedFilter {
        case .active:
            return L10n.emptyActive(store.lang)
        case .limited:
            return L10n.emptyLimited(store.lang)
        case .blocked:
            return L10n.emptyBlocked(store.lang)
        }
    }

    private var footerBar: some View {
        HStack {
            Button(action: onOpenStats) {
                Text("\(L10n.sessionPrefix(store.lang)) ↓ \(SpeedFormatter.formatBytes(store.snapshot.sessionRxBytes))  ↑ \(SpeedFormatter.formatBytes(store.snapshot.sessionTxBytes))")
                    .font(.system(size: 11, weight: .medium, design: .monospaced))
                    .monospacedDigit()
                    .lineLimit(1)
                    .foregroundColor(Theme.onSurfaceVariant)
            }
            .buttonStyle(.plain)
            .help(L10n.helpOpenStats(store.lang))

            Spacer()

            if canAddRule && store.hasAnyRules {
                Button {
                    store.resetAllRules()
                } label: {
                    Text(L10n.resetAllRules(store.lang))
                        .font(.system(size: 10.5, weight: .medium))
                        .lineLimit(1)
                        .fixedSize(horizontal: true, vertical: false)
                        .foregroundColor(Theme.coralRed)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(Theme.surfaceContainerHigh)
                        .clipShape(RoundedRectangle(cornerRadius: 6, style: .continuous))
                        .overlay(
                            RoundedRectangle(cornerRadius: 6, style: .continuous)
                                .stroke(Theme.outlineVariant.opacity(0.65), lineWidth: 1)
                        )
                }
                .buttonStyle(.plain)
                .help(L10n.helpResetAllRules(store.lang))
            }

            Button(action: onQuit) {
                Image(systemName: "power")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundColor(Theme.onSurfaceVariant)
                    .frame(width: 24, height: 24)
            }
            .buttonStyle(.plain)
            .keyboardShortcut("q", modifiers: .command)
            .help(L10n.helpQuit(store.lang))
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
        .background(Theme.surfaceLowest.opacity(0.8))
    }
}
