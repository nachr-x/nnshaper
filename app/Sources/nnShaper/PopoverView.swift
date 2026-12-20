import AppKit
import SwiftUI

struct PopoverView: View {
    @ObservedObject var store: AppStore
    var onAddApp: () -> Void
    var onOpenSettings: () -> Void
    var onQuit: () -> Void

    private var canAddRule: Bool {
        store.isDaemonConnected && store.snapshot.shaperAvailable
    }

    @MainActor
    private static let bundledAppIcon: NSImage? = {
        if let url = Bundle.main.url(forResource: "AppIcon", withExtension: "icns"),
           let image = NSImage(contentsOf: url) {
            return image
        }
        if Bundle.main.bundleURL.pathExtension == "app" {
            return NSApp.applicationIconImage
        }
        return nil
    }()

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
            if let appIcon = Self.bundledAppIcon {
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
                .help(store.isDaemonConnected ? "Enable / Pause Kernel Shaper" : "Install nnshaperd to enable shaping")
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
                .help(store.isPopoverPinned ? "Unpin Panel (Auto-hide on outside click)" : "Pin Panel (Keep open)")

                // Settings Gear
                Button(action: onOpenSettings) {
                    Image(systemName: "gearshape")
                        .font(.system(size: 14, weight: .medium))
                        .foregroundColor(Theme.onSurfaceVariant)
                        .frame(width: 26, height: 26)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help("Preferences & Daemon Setup")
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
                Text(active ? "Kernel Shaper Active" : "Shaper Paused")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundColor(active ? Theme.emeraldGreen : Theme.onSurfaceVariant)
            }
        } else {
            Button(action: onOpenSettings) {
                HStack(spacing: 4) {
                    Circle()
                        .fill(Theme.amberThrottle)
                        .frame(width: 6, height: 6)
                    Text("Monitor Only · Enable Shaper")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundColor(Theme.amberThrottle)
                }
            }
            .buttonStyle(.plain)
            .help("Click to install nnshaperd for per-app throttling & blocking")
        }
    }

    private var globalSpeedCard: some View {
        VStack(spacing: 10) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: 5) {
                        Circle().fill(Theme.electricBlue).frame(width: 6, height: 6)
                        Text("Download")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundColor(Theme.onSurfaceVariant)
                    }
                    Text("↓ \(SpeedFormatter.formatDisplayRate(store.menuBarRxBps, unit: store.speedUnit, threshold: store.menuBarNoiseThreshold))")
                        .font(.system(size: 19, weight: .semibold, design: .monospaced))
                        .monospacedDigit()
                        .foregroundColor(Theme.electricBlue)
                }

                Spacer()

                VStack(alignment: .trailing, spacing: 2) {
                    HStack(spacing: 5) {
                        Circle().fill(Theme.emeraldGreen).frame(width: 6, height: 6)
                        Text("Upload")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundColor(Theme.onSurfaceVariant)
                    }
                    Text("↑ \(SpeedFormatter.formatDisplayRate(store.menuBarTxBps, unit: store.speedUnit, threshold: store.menuBarNoiseThreshold))")
                        .font(.system(size: 19, weight: .semibold, design: .monospaced))
                        .monospacedDigit()
                        .foregroundColor(Theme.emeraldGreen)
                }
            }

            SparklineView(history: store.snapshot.history)
        }
        .padding(12)
        .background(Theme.surfaceContainer)
        .clipShape(RoundedRectangle(cornerRadius: Theme.radiusCard, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: Theme.radiusCard, style: .continuous)
                .stroke(Theme.outlineVariant.opacity(0.55), lineWidth: 1)
        )
    }

    private var filterRow: some View {
        HStack(spacing: 6) {
            HStack(spacing: 2) {
                ForEach(AppFilterTab.allCases) { tab in
                    let isSelected = store.selectedFilter == tab
                    Button {
                        store.selectedFilter = tab
                    } label: {
                        Text(tab.rawValue)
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
                TextField("Filter apps...", text: $store.searchText)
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

            Button(action: onAddApp) {
                Image(systemName: "plus")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundColor(Theme.onSurfaceVariant)
                    .opacity(canAddRule ? 1.0 : 0.45)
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
            .disabled(!canAddRule)
            .help(canAddRule ? "Add app rule from Applications..." : "Install nnshaperd to add app rules")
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
                    if store.selectedFilter != .active && store.searchText.isEmpty && canAddRule {
                        Button(action: onAddApp) {
                            Label("Add App...", systemImage: "plus")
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
            return "No apps matching \"\(store.searchText)\""
        }
        switch store.selectedFilter {
        case .active:
            return "Waiting for active network traffic..."
        case .limited:
            return "No throttled apps"
        case .blocked:
            return "No blocked apps"
        }
    }

    private var footerBar: some View {
        HStack {
            Text("Session: ↓ \(SpeedFormatter.formatBytes(store.snapshot.sessionRxBytes))  ↑ \(SpeedFormatter.formatBytes(store.snapshot.sessionTxBytes))")
                .font(.system(size: 11, weight: .medium, design: .monospaced))
                .monospacedDigit()
                .foregroundColor(Theme.onSurfaceVariant)

            Spacer()

            Button {
                store.resetAllRules()
            } label: {
                Text("Reset All Rules")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundColor(Theme.onSurfaceVariant)
                    .opacity(store.isDaemonConnected && store.hasAnyRules ? 1.0 : 0.45)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 3)
            }
            .buttonStyle(.plain)
            .disabled(!store.isDaemonConnected || !store.hasAnyRules)
            .help("Clear all speed limits and blocked apps")

            Button(action: onQuit) {
                Image(systemName: "power")
                    .font(.system(size: 12, weight: .semibold))
                    .foregroundColor(Theme.onSurfaceVariant)
                    .frame(width: 24, height: 24)
            }
            .buttonStyle(.plain)
            .keyboardShortcut("q", modifiers: .command)
            .help("Quit nnShaper (⌘Q)")
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
        .background(Theme.surfaceLowest.opacity(0.8))
    }
}
