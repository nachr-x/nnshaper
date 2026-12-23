import AppKit
import Foundation
import ServiceManagement

@MainActor
final class AppStore: ObservableObject {
    static let globalRuleEditorKey = "__global__"

    @Published var snapshot: DaemonSnapshot = .empty
    @Published var menuBarRxBps: UInt64 = 0
    @Published var menuBarTxBps: UInt64 = 0
    @Published private(set) var orderedAppIds: [String] = []
    @Published private(set) var visibleActiveAppIds: [String] = []
    @Published private(set) var stagedApps: [AppTrafficEntry] = []
    @Published private(set) var scrollFocusRequest: ScrollFocusRequest?
    @Published var isDaemonConnected: Bool = false
    @Published var selectedFilter: AppFilterTab = .active {
        didSet {
            if oldValue != selectedFilter {
                stagedApps.removeAll()
                pendingBlockConfirmAppId = nil
            }
        }
    }
    @Published var pendingBlockConfirmAppId: String? = nil
    @Published var searchText: String = ""
    @Published var expandedAppId: String? {
        didSet {
            if expandedAppId != nil && isGlobalLimitExpanded {
                isGlobalLimitExpanded = false
            }
            if activeLimitEditor?.appId != expandedAppId && !(isGlobalLimitExpanded && activeLimitEditor?.appId == Self.globalRuleEditorKey) {
                activeLimitEditor = nil
            }
            if oldValue != expandedAppId {
                if pendingBlockConfirmAppId != expandedAppId {
                    pendingBlockConfirmAppId = nil
                }
                pruneCompletedStagedApps(using: snapshot.apps)
                if selectedFilter == .active,
                   let oldId = oldValue,
                   snapshot.apps.first(where: { $0.appId == oldId })?.rule?.hasActiveLimit == true {
                    promoteToTopOfVisibleActive(oldId)
                }
            }
            syncInteractionFreeze()
        }
    }
    @Published var isGlobalLimitExpanded: Bool = false {
        didSet {
            if isGlobalLimitExpanded {
                if expandedAppId != nil {
                    expandedAppId = nil
                }
            } else if oldValue {
                if activeLimitEditor?.appId == Self.globalRuleEditorKey {
                    activeLimitEditor = nil
                }
                draftDlSlider.removeValue(forKey: Self.globalRuleEditorKey)
                draftUlSlider.removeValue(forKey: Self.globalRuleEditorKey)
            }
        }
    }
    @Published var hoveredAppId: String? {
        didSet { syncInteractionFreeze() }
    }
    @Published var draftDlSlider: [String: Double] = [:] {
        didSet { syncInteractionFreeze() }
    }
    @Published var draftUlSlider: [String: Double] = [:] {
        didSet { syncInteractionFreeze() }
    }
    @Published var activeLimitEditor: LimitEditorTarget? {
        didSet {
            customLimitError = nil
            syncInteractionFreeze()
        }
    }
    @Published var customLimitInput: String = ""
    @Published var customLimitError: CustomInputError? = nil
    @Published var appLanguage: AppLanguage {
        didSet {
            UserDefaults.standard.set(appLanguage.rawValue, forKey: "nnshaper.language")
        }
    }
    var lang: ResolvedLanguage { appLanguage.resolved }
    @Published var speedUnit: SpeedUnit {
        didSet {
            UserDefaults.standard.set(speedUnit.rawValue, forKey: "nnshaper.speedUnit")
        }
    }
    @Published var menuBarNoiseThreshold: MenuBarNoiseThreshold {
        didSet {
            UserDefaults.standard.set(Int(menuBarNoiseThreshold.rawValue), forKey: "nnshaper.menuBarNoiseThreshold")
            recomputeDisplayRates(resetSmoothing: true)
            refreshAppOrder(force: !isActivelyInteractingWithList && !isSortGraceFrozen)
        }
    }
    @Published var launchAtLogin: Bool = false
    @Published var launchAtLoginError: String?
    @Published var isManagingDaemon: Bool = false
    @Published var daemonActionMessage: DaemonActionMessage?
    @Published var isPopoverPinned: Bool = false
    @Published var maxAppListHeight: CGFloat = 380

    var onOpenSettings: (() -> Void)?
    var onPinStateChanged: ((Bool) -> Void)?

    private static let launchAgentLabel = "dev.nachr.nnshaper"
    private var launchAgentURL: URL {
        FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Library/LaunchAgents/\(Self.launchAgentLabel).plist")
    }

    private let daemonClient = DaemonClient()
    private let localMonitor = LocalMonitor()
    private let workerQueue = DispatchQueue(label: "dev.nachr.nnshaper.poll", qos: .utility)
    private var timer: Timer?
    private var smoothedMenuBarRx: Double = 0
    private var smoothedMenuBarTx: Double = 0
    private var appLastActiveTime: [String: Double] = [:]
    private var isHoveringAppList: Bool = false
    private var isSortGraceFrozen: Bool = false
    private var lastActivelyInteracting: Bool = false
    private var lastReorderTime: Date = .distantPast
    private var unfreezeWorkItem: DispatchWorkItem?
    private var pendingForceReorderOnNextSnapshot: Bool = false
    private var scrollFocusCounter: Int = 0

    init() {
        let savedLanguage = UserDefaults.standard.string(forKey: "nnshaper.language")
        self.appLanguage = AppLanguage(rawValue: savedLanguage ?? "") ?? .system
        let savedUnit = UserDefaults.standard.string(forKey: "nnshaper.speedUnit")
        self.speedUnit = SpeedUnit(rawValue: savedUnit ?? "") ?? .bytesPerSec
        if let savedThreshold = UserDefaults.standard.object(forKey: "nnshaper.menuBarNoiseThreshold") as? NSNumber,
           let parsed = MenuBarNoiseThreshold(rawValue: savedThreshold.uint64Value) {
            self.menuBarNoiseThreshold = parsed
        } else {
            self.menuBarNoiseThreshold = .kb1
        }
        self.launchAtLogin = FileManager.default.fileExists(atPath: launchAgentURL.path)
    }

    func start() {
        localMonitor.startNettopIfNeeded()
        pollOnce()
        timer?.invalidate()
        let newTimer = Timer(timeInterval: 1.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.pollOnce()
            }
        }
        RunLoop.main.add(newTimer, forMode: .common)
        timer = newTimer
    }

    func refreshNow() {
        pollOnce()
    }

    func setAppListHovering(_ hovering: Bool) {
        isHoveringAppList = hovering
        syncInteractionFreeze()
    }

    func handlePopoverWillOpen() {
        unfreezeWorkItem?.cancel()
        unfreezeWorkItem = nil
        isHoveringAppList = false
        isSortGraceFrozen = false
        hoveredAppId = nil
        expandedAppId = nil
        isGlobalLimitExpanded = false
        pendingBlockConfirmAppId = nil
        stagedApps.removeAll()
        activeLimitEditor = nil
        lastActivelyInteracting = false
        pendingForceReorderOnNextSnapshot = true
        refreshAppOrder(force: true)
        pollOnce()
    }

    func handlePopoverDidClose() {
        unfreezeWorkItem?.cancel()
        unfreezeWorkItem = nil
        isHoveringAppList = false
        isSortGraceFrozen = false
        hoveredAppId = nil
        isGlobalLimitExpanded = false
        pendingBlockConfirmAppId = nil
        stagedApps.removeAll()
        activeLimitEditor = nil
        lastActivelyInteracting = false
    }

    func togglePopoverPinned() {
        isPopoverPinned.toggle()
        onPinStateChanged?(isPopoverPinned)
    }

    func updateMaxAppListHeight(forScreenVisibleHeight visibleHeight: CGFloat) {
        let chromeHeight: CGFloat = 276
        let targetTotalHeight = (visibleHeight * 0.60).rounded()
        let maxSafe = max(220, visibleHeight - chromeHeight - 48)
        let preferred = min(380, max(340, targetTotalHeight - chromeHeight))
        let next = min(preferred, maxSafe)
        if abs(maxAppListHeight - next) >= 1 {
            maxAppListHeight = next
        }
    }

    func toggleLimitEditor(appId: String, direction: LimitDirection, currentBps: UInt64?) {
        let target = LimitEditorTarget(appId: appId, direction: direction)
        customLimitError = nil
        if activeLimitEditor == target {
            activeLimitEditor = nil
        } else {
            customLimitInput = ThrottleScale.prefillCustomText(for: currentBps, speedUnit: speedUnit)
            activeLimitEditor = target
        }
    }

    func closeLimitEditor() {
        customLimitError = nil
        activeLimitEditor = nil
    }

    func stop() {
        unfreezeWorkItem?.cancel()
        unfreezeWorkItem = nil
        timer?.invalidate()
        timer = nil
        localMonitor.stopNettop()
        daemonClient.disconnect()
    }

    private func pollOnce() {
        let client = self.daemonClient
        let monitor = self.localMonitor
        workerQueue.async { [weak self] in
            guard let self else { return }
            if let daemonSnap = client.getSnapshot() {
                DispatchQueue.main.async {
                    if !self.isDaemonConnected {
                        monitor.stopNettop()
                    }
                    self.isDaemonConnected = true
                    self.applySnapshot(daemonSnap)
                }
            } else {
                monitor.startNettopIfNeeded()
                let fallbackSnap = monitor.sampleSnapshot()
                DispatchQueue.main.async {
                    self.isDaemonConnected = false
                    self.applySnapshot(fallbackSnap)
                }
            }
        }
    }

    private var isActivelyInteractingWithList: Bool {
        expandedAppId != nil
            || activeLimitEditor != nil
            || isHoveringAppList
            || hoveredAppId != nil
            || !draftDlSlider.isEmpty
            || !draftUlSlider.isEmpty
    }

    private func syncInteractionFreeze() {
        let nowInteracting = isActivelyInteractingWithList
        let wasInteracting = lastActivelyInteracting
        lastActivelyInteracting = nowInteracting

        if nowInteracting {
            unfreezeWorkItem?.cancel()
            unfreezeWorkItem = nil
            isSortGraceFrozen = false
            return
        }

        if wasInteracting {
            isSortGraceFrozen = true
            unfreezeWorkItem?.cancel()
            let item = DispatchWorkItem { [weak self] in
                Task { @MainActor [weak self] in
                    guard let self else { return }
                    self.unfreezeWorkItem = nil
                    self.isSortGraceFrozen = false
                    if !self.isActivelyInteractingWithList {
                        self.refreshAppOrder(force: true)
                    }
                }
            }
            unfreezeWorkItem = item
            DispatchQueue.main.asyncAfter(deadline: .now() + 1.0, execute: item)
        }
    }

    private func pruneCompletedStagedApps(using apps: [AppTrafficEntry]) {
        guard !stagedApps.isEmpty else { return }
        let byId = Dictionary(uniqueKeysWithValues: apps.map { ($0.appId, $0) })
        stagedApps.removeAll { entry in
            guard let live = byId[entry.appId] else { return false }
            if live.isBlocked {
                return true
            }
            // Keep the slot pinned while the user is still editing this expanded row
            // so setting download limit doesn't shift the card before setting upload limit.
            if expandedAppId == entry.appId {
                return false
            }
            if live.rule?.hasActiveLimit == true {
                return true
            }
            if selectedFilter == .active {
                return true
            }
            return false
        }
    }

    private func applySnapshot(_ newSnapshot: DaemonSnapshot) {
        self.snapshot = newSnapshot
        pruneCompletedStagedApps(using: newSnapshot.apps)
        recomputeDisplayRates(resetSmoothing: false)
        let force = pendingForceReorderOnNextSnapshot
        pendingForceReorderOnNextSnapshot = false
        refreshAppOrder(force: force)
    }

    private func requestScrollFocus(to appId: String) {
        scrollFocusCounter &+= 1
        scrollFocusRequest = ScrollFocusRequest(appId: appId, token: scrollFocusCounter)
    }

    private func promoteToTopOfVisibleActive(_ appId: String) {
        var next = visibleActiveAppIds.filter { $0 != appId }
        next.insert(appId, at: 0)
        if visibleActiveAppIds != next {
            visibleActiveAppIds = next
        }
    }

    func addManualApps(from urls: [URL]) {
        var seenIds = Set<String>()
        var resolvedApps: [AppIdentityResolver.ResolvedApp] = []
        for url in urls {
            guard let resolved = AppIdentityResolver.resolve(url: url),
                  seenIds.insert(resolved.appId).inserted else { continue }
            resolvedApps.append(resolved)
        }
        guard !resolvedApps.isEmpty else { return }
        searchText = ""

        let existingById = Dictionary(uniqueKeysWithValues: snapshot.apps.map { ($0.appId, $0) })

        if selectedFilter == .blocked {
            guard isDaemonConnected else {
                daemonActionMessage = .requiresDaemon
                onOpenSettings?()
                return
            }
            var normalTargets: [(appId: String, dl: UInt64?, ul: UInt64?)] = []
            var criticalApps: [AppIdentityResolver.ResolvedApp] = []
            for resolved in resolvedApps {
                let prot = AppBlockGuard.protection(for: resolved.appId)
                if prot == .selfApp {
                    continue
                }
                let existing = existingById[resolved.appId]
                if prot == .critical && existing?.isBlocked != true {
                    criticalApps.append(resolved)
                } else {
                    let rule = existing?.rule
                    normalTargets.append((resolved.appId, rule?.downloadLimitBps, rule?.uploadLimitBps))
                }
            }

            if !criticalApps.isEmpty {
                var newlyStaged: [AppTrafficEntry] = []
                for resolved in criticalApps {
                    if let existing = existingById[resolved.appId] {
                        newlyStaged.append(existing)
                    } else {
                        newlyStaged.append(AppTrafficEntry(
                            appId: resolved.appId,
                            name: resolved.name,
                            bundlePath: resolved.bundlePath,
                            rxBps: 0,
                            txBps: 0,
                            sessionRxBytes: 0,
                            sessionTxBytes: 0,
                            pids: [],
                            activePortsCount: 0,
                            rule: nil,
                            lastActiveUnixMs: 0
                        ))
                    }
                }
                let existingStagedIds = Set(stagedApps.map(\.appId))
                stagedApps.insert(
                    contentsOf: newlyStaged.filter { !existingStagedIds.contains($0.appId) },
                    at: 0
                )
                let firstCriticalId = criticalApps[0].appId
                expandedAppId = firstCriticalId
                pendingBlockConfirmAppId = firstCriticalId
                requestScrollFocus(to: firstCriticalId)
            } else {
                stagedApps.removeAll()
            }

            if !normalTargets.isEmpty {
                let firstAppId = normalTargets[0].appId
                let isSingle = (normalTargets.count == 1 && criticalApps.isEmpty)
                let shouldFocusNormal = criticalApps.isEmpty
                let client = self.daemonClient
                workerQueue.async { [weak self] in
                    guard let self else { return }
                    for target in normalTargets {
                        _ = client.setRule(
                            appId: target.appId,
                            downloadLimitBps: target.dl,
                            uploadLimitBps: target.ul,
                            blocked: true
                        )
                    }
                    if let snap = client.getSnapshot() {
                        DispatchQueue.main.async {
                            self.applySnapshot(snap)
                            if shouldFocusNormal {
                                self.expandedAppId = isSingle ? firstAppId : nil
                                self.requestScrollFocus(to: firstAppId)
                            }
                        }
                    }
                }
            }
            return
        }

        if resolvedApps.count == 1, let existing = existingById[resolvedApps[0].appId], existing.rule != nil {
            stagedApps.removeAll()
            selectedFilter = existing.isBlocked ? .blocked : .limited
            expandedAppId = existing.appId
            requestScrollFocus(to: existing.appId)
            return
        }

        // Switch to Limited tab first because selectedFilter.didSet clears stagedApps.
        selectedFilter = .limited

        var newlyStaged: [AppTrafficEntry] = []
        for resolved in resolvedApps {
            let existing = existingById[resolved.appId]
            if existing?.isLimited == true || existing?.isBlocked == true {
                continue
            }
            if let existing {
                newlyStaged.append(existing)
            } else {
                let entry = AppTrafficEntry(
                    appId: resolved.appId,
                    name: resolved.name,
                    bundlePath: resolved.bundlePath,
                    rxBps: 0,
                    txBps: 0,
                    sessionRxBytes: 0,
                    sessionTxBytes: 0,
                    pids: [],
                    activePortsCount: 0,
                    rule: nil,
                    lastActiveUnixMs: nil
                )
                newlyStaged.append(entry)
            }
        }

        if !newlyStaged.isEmpty {
            let newIds = Set(newlyStaged.map(\.appId))
            stagedApps = newlyStaged + stagedApps.filter { !newIds.contains($0.appId) }
        }

        let focusId = newlyStaged.first?.appId ?? resolvedApps[0].appId
        expandedAppId = focusId
        requestScrollFocus(to: focusId)
    }

    func displayRxBps(for app: AppTrafficEntry) -> UInt64 {
        app.rxBps
    }

    func displayTxBps(for app: AppTrafficEntry) -> UInt64 {
        app.txBps
    }

    private func recomputeDisplayRates(resetSmoothing: Bool) {
        let threshold = menuBarNoiseThreshold.rawValue
        let nextRx = filterRate(
            raw: snapshot.globalRxBps,
            smoothed: &smoothedMenuBarRx,
            threshold: threshold,
            reset: resetSmoothing
        )
        let nextTx = filterRate(
            raw: snapshot.globalTxBps,
            smoothed: &smoothedMenuBarTx,
            threshold: threshold,
            reset: resetSmoothing
        )
        if menuBarRxBps != nextRx {
            menuBarRxBps = nextRx
        }
        if menuBarTxBps != nextTx {
            menuBarTxBps = nextTx
        }

        let nowSec = Date().timeIntervalSince1970
        for app in snapshot.apps {
            if (app.rxBps &+ app.txBps) > 0 {
                appLastActiveTime[app.appId] = nowSec
            } else if appLastActiveTime[app.appId] == nil,
                      let daemonMs = app.lastActiveUnixMs,
                      daemonMs > 0 {
                appLastActiveTime[app.appId] = Double(daemonMs) / 1000.0
            }
        }

        if appLastActiveTime.count > 200 {
            let liveIds = Set(snapshot.apps.map(\.appId))
            appLastActiveTime = appLastActiveTime.filter { liveIds.contains($0.key) }
        }
    }

    private func filterRate(raw: UInt64, smoothed: inout Double, threshold: UInt64, reset: Bool) -> UInt64 {
        if threshold == 0 {
            smoothed = Double(raw)
            return raw
        }
        if raw < threshold {
            smoothed = 0
            return 0
        }
        if reset || smoothed == 0 {
            smoothed = Double(raw)
        } else {
            smoothed = 0.7 * Double(raw) + 0.3 * smoothed
        }
        return UInt64(smoothed.rounded())
    }

    private func lastActiveTimestamp(for app: AppTrafficEntry) -> Double {
        if let tracked = appLastActiveTime[app.appId] {
            return tracked
        }
        if let daemonMs = app.lastActiveUnixMs, daemonMs > 0 {
            return Double(daemonMs) / 1000.0
        }
        return 0
    }

    private func sortAppsByMetrics(_ apps: [AppTrafficEntry]) -> [AppTrafficEntry] {
        apps.sorted { lhs, rhs in
            let lhsSpeed = displayRxBps(for: lhs) &+ displayTxBps(for: lhs)
            let rhsSpeed = displayRxBps(for: rhs) &+ displayTxBps(for: rhs)
            if lhsSpeed != rhsSpeed { return lhsSpeed > rhsSpeed }

            let lhsLru = lastActiveTimestamp(for: lhs)
            let rhsLru = lastActiveTimestamp(for: rhs)
            if lhsLru != rhsLru { return lhsLru > rhsLru }

            let lhsSession = lhs.sessionRxBytes &+ lhs.sessionTxBytes
            let rhsSession = rhs.sessionRxBytes &+ rhs.sessionTxBytes
            if lhsSession != rhsSession { return lhsSession > rhsSession }

            return lhs.name < rhs.name
        }
    }

    private func isActiveTabCandidate(_ app: AppTrafficEntry) -> Bool {
        app.rxBps > 0
            || app.txBps > 0
            || (app.sessionRxBytes &+ app.sessionTxBytes) > 0
            || app.appId == expandedAppId
    }

    private func computeVisibleActiveIds(from ordered: [AppTrafficEntry]) -> [String] {
        ordered.filter(isActiveTabCandidate).map(\.appId)
    }

    private func refreshAppOrder(force: Bool) {
        if snapshot.apps.isEmpty {
            if !orderedAppIds.isEmpty {
                orderedAppIds = []
            }
            if !visibleActiveAppIds.isEmpty {
                visibleActiveAppIds = []
            }
            return
        }

        let passiveDue = !isActivelyInteractingWithList
            && !isSortGraceFrozen
            && Date().timeIntervalSince(lastReorderTime) >= 2.0

        let needsInitialVisible = visibleActiveAppIds.isEmpty && snapshot.apps.contains(where: isActiveTabCandidate)

        if force || orderedAppIds.isEmpty || needsInitialVisible || passiveDue {
            let sorted = sortAppsByMetrics(snapshot.apps)
            let next = sorted.map(\.appId)
            if orderedAppIds != next {
                orderedAppIds = next
            }
            let nextVisible = computeVisibleActiveIds(from: sorted)
            if visibleActiveAppIds != nextVisible {
                visibleActiveAppIds = nextVisible
            }
            lastReorderTime = Date()
            return
        }

        // Preserve current order while appending any newly appeared apps at the bottom.
        let byId = Dictionary(uniqueKeysWithValues: snapshot.apps.map { ($0.appId, $0) })
        var merged: [String] = []
        merged.reserveCapacity(snapshot.apps.count)
        var seen = Set<String>()
        for id in orderedAppIds where byId[id] != nil {
            merged.append(id)
            seen.insert(id)
        }
        let newcomers = snapshot.apps.filter { !seen.contains($0.appId) }
        if !newcomers.isEmpty {
            for app in sortAppsByMetrics(newcomers) {
                merged.append(app.appId)
            }
        }
        if orderedAppIds != merged {
            orderedAppIds = merged
        }

        // Freeze visible active order while user interacts so rows never jump out from under the cursor,
        // while still appending any newly appeared active apps at the bottom.
        var mergedVisible: [String] = []
        mergedVisible.reserveCapacity(merged.count)
        var visibleSeen = Set<String>()
        for id in visibleActiveAppIds {
            if let app = byId[id], isActiveTabCandidate(app) {
                mergedVisible.append(id)
                visibleSeen.insert(id)
            }
        }
        for id in merged where !visibleSeen.contains(id) {
            if let app = byId[id], isActiveTabCandidate(app) {
                mergedVisible.append(id)
                visibleSeen.insert(id)
            }
        }
        if visibleActiveAppIds != mergedVisible {
            visibleActiveAppIds = mergedVisible
        }
    }

    var filteredApps: [AppTrafficEntry] {
        let query = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let byId = Dictionary(uniqueKeysWithValues: snapshot.apps.map { ($0.appId, $0) })

        var result: [AppTrafficEntry]
        if selectedFilter == .active && query.isEmpty {
            result = visibleActiveAppIds.compactMap { byId[$0] }
        } else {
            let ordered = orderedAppIds.compactMap { byId[$0] }
            let source = ordered.isEmpty && !snapshot.apps.isEmpty ? sortAppsByMetrics(snapshot.apps) : ordered

            result = source.filter { app in
                let matchesTab: Bool
                switch selectedFilter {
                case .active:
                    matchesTab = true
                case .limited:
                    matchesTab = app.isLimited
                case .blocked:
                    matchesTab = app.isBlocked
                }
                if !matchesTab { return false }
                if query.isEmpty { return true }
                return app.name.lowercased().contains(query) || app.appId.lowercased().contains(query)
            }
        }

        if !stagedApps.isEmpty {
            let stagedIds = Set(stagedApps.map(\.appId))
            result.removeAll { stagedIds.contains($0.appId) }
            let prepended = stagedApps.compactMap { staged -> AppTrafficEntry? in
                let candidate = byId[staged.appId] ?? staged
                let matchesQuery = query.isEmpty
                    || candidate.name.lowercased().contains(query)
                    || candidate.appId.lowercased().contains(query)
                return matchesQuery ? candidate : nil
            }
            if !prepended.isEmpty {
                result.insert(contentsOf: prepended, at: 0)
            }
        }

        return result
    }

    func toggleMasterShaper() {
        guard isDaemonConnected else {
            onOpenSettings?()
            return
        }
        let target = !snapshot.shaperEnabled
        let client = self.daemonClient
        workerQueue.async { [weak self] in
            guard let self else { return }
            _ = client.setEnabled(target)
            if let snap = client.getSnapshot() {
                DispatchQueue.main.async {
                    self.applySnapshot(snap)
                }
            }
        }
    }

    func setRule(appId: String, downloadLimitBps: UInt64?, uploadLimitBps: UInt64?, blocked: Bool) {
        let wasStaged = stagedApps.contains(where: { $0.appId == appId })
        let isClearing = !blocked && downloadLimitBps == nil && uploadLimitBps == nil
        if isClearing {
            stagedApps.removeAll { $0.appId == appId }
            if !snapshot.apps.contains(where: { $0.appId == appId }) && expandedAppId == appId {
                expandedAppId = nil
            }
            if !isDaemonConnected && wasStaged {
                return
            }
        }
        guard isDaemonConnected else {
            daemonActionMessage = .requiresDaemon
            onOpenSettings?()
            return
        }
        let isLimitedRule = !blocked && (downloadLimitBps != nil || uploadLimitBps != nil)
        let client = self.daemonClient
        workerQueue.async { [weak self] in
            guard let self else { return }
            _ = client.setRule(
                appId: appId,
                downloadLimitBps: downloadLimitBps,
                uploadLimitBps: uploadLimitBps,
                blocked: blocked
            )
            if let snap = client.getSnapshot() {
                DispatchQueue.main.async {
                    self.applySnapshot(snap)
                    if wasStaged && snap.apps.contains(where: { $0.appId == appId }) {
                        if blocked {
                            if self.stagedApps.isEmpty && self.selectedFilter != .blocked {
                                self.selectedFilter = .blocked
                                self.requestScrollFocus(to: appId)
                            } else if !self.stagedApps.isEmpty && self.expandedAppId == appId {
                                self.expandedAppId = nil
                            }
                        } else {
                            if self.selectedFilter == .active {
                                self.promoteToTopOfVisibleActive(appId)
                            } else if isLimitedRule && self.selectedFilter == .blocked && self.stagedApps.isEmpty {
                                self.selectedFilter = .limited
                                self.requestScrollFocus(to: appId)
                            }
                        }
                    }
                }
            }
        }
    }

    var hasAnyRules: Bool {
        snapshot.globalRule?.hasActiveLimit == true
            || snapshot.apps.contains { $0.rule?.hasActiveLimit == true }
    }

    func setGlobalRule(downloadLimitBps: UInt64?, uploadLimitBps: UInt64?) {
        guard isDaemonConnected else {
            daemonActionMessage = .requiresDaemon
            onOpenSettings?()
            return
        }
        let client = self.daemonClient
        workerQueue.async { [weak self] in
            guard let self else { return }
            _ = client.setGlobalRule(
                downloadLimitBps: downloadLimitBps,
                uploadLimitBps: uploadLimitBps
            )
            if let snap = client.getSnapshot() {
                DispatchQueue.main.async {
                    self.applySnapshot(snap)
                }
            }
        }
    }

    func resetAllRules() {
        guard isDaemonConnected else { return }
        let client = self.daemonClient
        workerQueue.async { [weak self] in
            guard let self else { return }
            _ = client.resetAll()
            if let snap = client.getSnapshot() {
                DispatchQueue.main.async {
                    self.applySnapshot(snap)
                }
            }
        }
    }

    func toggleLaunchAtLogin() {
        launchAtLoginError = nil
        let fm = FileManager.default
        let plistURL = launchAgentURL
        do {
            if launchAtLogin {
                if fm.fileExists(atPath: plistURL.path) {
                    try fm.removeItem(at: plistURL)
                }
                try? SMAppService.mainApp.unregister()
                launchAtLogin = false
            } else {
                guard let executablePath = Bundle.main.executablePath ?? ProcessInfo.processInfo.arguments.first,
                      !executablePath.isEmpty else {
                    throw NSError(
                        domain: Self.launchAgentLabel,
                        code: 1,
                        userInfo: [NSLocalizedDescriptionKey: "Executable path not found"]
                    )
                }
                let launchAgentsDir = plistURL.deletingLastPathComponent()
                try fm.createDirectory(at: launchAgentsDir, withIntermediateDirectories: true)
                let plist: [String: Any] = [
                    "Label": Self.launchAgentLabel,
                    "ProgramArguments": [executablePath],
                    "RunAtLoad": true,
                    "KeepAlive": false,
                    "LimitLoadToSessionType": "Aqua",
                    "ProcessType": "Interactive",
                ]
                let data = try PropertyListSerialization.data(fromPropertyList: plist, format: .xml, options: 0)
                try data.write(to: plistURL, options: .atomic)
                try? SMAppService.mainApp.unregister()
                launchAtLogin = true
            }
        } catch {
            launchAtLoginError = error.localizedDescription
            launchAtLogin = fm.fileExists(atPath: plistURL.path)
        }
    }

    func installDaemon() {
        runPrivilegedResourceScript(named: "install-daemon.sh", successMessage: .daemonInstalled)
    }

    func uninstallDaemon() {
        runPrivilegedResourceScript(named: "uninstall-daemon.sh", successMessage: .daemonUninstalled)
    }

    private func runPrivilegedResourceScript(named scriptName: String, successMessage: DaemonActionMessage) {
        guard let scriptPath = resolveResourceScriptPath(named: scriptName) else {
            daemonActionMessage = .scriptNotFound(scriptName)
            return
        }

        isManagingDaemon = true
        daemonActionMessage = nil

        workerQueue.async { [weak self] in
            guard let self else { return }
            let escaped = scriptPath.replacingOccurrences(of: "\"", with: "\\\"")
            let appleScript = "do shell script \"bash \\\"\(escaped)\\\"\" with administrator privileges"

            let proc = Process()
            proc.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
            proc.arguments = ["-e", appleScript]
            let errPipe = Pipe()
            proc.standardError = errPipe

            var resultMessage: DaemonActionMessage?
            do {
                try proc.run()
                proc.waitUntilExit()
                if proc.terminationStatus == 0 {
                    resultMessage = successMessage
                } else {
                    let errData = errPipe.fileHandleForReading.readDataToEndOfFile()
                    let errStr = String(data: errData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
                    if errStr.contains("(-128)") || errStr.localizedCaseInsensitiveContains("user canceled") {
                        resultMessage = nil
                    } else {
                        resultMessage = errStr.isEmpty ? .canceledOrFailed : .raw(errStr)
                    }
                }
            } catch {
                resultMessage = .raw(error.localizedDescription)
            }

            DispatchQueue.main.async {
                self.isManagingDaemon = false
                self.daemonActionMessage = resultMessage
                self.pollOnce()
            }
        }
    }

    private func resolveResourceScriptPath(named name: String) -> String? {
        if let resPath = Bundle.main.resourcePath {
            let candidate = URL(fileURLWithPath: resPath).appendingPathComponent(name).path
            if FileManager.default.fileExists(atPath: candidate) {
                return candidate
            }
        }
        // Fallback when running from `swift run` during local dev
        let cwdCandidate = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
            .appendingPathComponent("scripts")
            .appendingPathComponent(name).path
        if FileManager.default.fileExists(atPath: cwdCandidate) {
            return cwdCandidate
        }
        let parentCandidate = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
            .deletingLastPathComponent()
            .appendingPathComponent("scripts")
            .appendingPathComponent(name).path
        if FileManager.default.fileExists(atPath: parentCandidate) {
            return parentCandidate
        }
        return nil
    }
}
