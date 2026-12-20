import AppKit
import Foundation
import ServiceManagement

@MainActor
final class AppStore: ObservableObject {
    @Published var snapshot: DaemonSnapshot = .empty
    @Published var menuBarRxBps: UInt64 = 0
    @Published var menuBarTxBps: UInt64 = 0
    @Published var displayAppRates: [String: DisplayRate] = [:]
    @Published private(set) var orderedAppIds: [String] = []
    @Published private(set) var visibleActiveAppIds: [String] = []
    @Published private(set) var stagedApp: AppTrafficEntry?
    @Published private(set) var scrollFocusRequest: ScrollFocusRequest?
    @Published var isDaemonConnected: Bool = false
    @Published var selectedFilter: AppFilterTab = .active
    @Published var searchText: String = ""
    @Published var expandedAppId: String? {
        didSet {
            if activeLimitEditor?.appId != expandedAppId {
                activeLimitEditor = nil
            }
            if let staged = stagedApp, expandedAppId != staged.appId {
                stagedApp = nil
            }
            syncInteractionFreeze()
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
        didSet { syncInteractionFreeze() }
    }
    @Published var customLimitInput: String = ""
    @Published var customLimitUnit: CustomInputUnit = .kilo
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

    private let activeMinimumVisibleCount = 7
    private let daemonClient = DaemonClient()
    private let localMonitor = LocalMonitor()
    private let workerQueue = DispatchQueue(label: "dev.nachr.nnshaper.poll", qos: .utility)
    private var timer: Timer?
    private var smoothedMenuBarRx: Double = 0
    private var smoothedMenuBarTx: Double = 0
    private var smoothedAppRates: [String: (rx: Double, tx: Double)] = [:]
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
        stagedApp = nil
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
        stagedApp = nil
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
        if activeLimitEditor == target {
            activeLimitEditor = nil
        } else {
            let prefill = ThrottleScale.prefillInput(for: currentBps, speedUnit: speedUnit)
            customLimitInput = prefill.text
            customLimitUnit = prefill.unit
            activeLimitEditor = target
        }
    }

    func closeLimitEditor() {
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

    private func applySnapshot(_ newSnapshot: DaemonSnapshot) {
        self.snapshot = newSnapshot
        if let staged = stagedApp, newSnapshot.apps.contains(where: { $0.appId == staged.appId }) {
            stagedApp = nil
        }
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

    func stageManualApp(from url: URL) {
        guard let resolved = AppIdentityResolver.resolve(url: url) else { return }
        searchText = ""

        if let existing = snapshot.apps.first(where: { $0.appId == resolved.appId }) {
            stagedApp = nil
            if existing.isBlocked {
                selectedFilter = .blocked
            } else if existing.isLimited {
                selectedFilter = .limited
            } else {
                selectedFilter = .active
                promoteToTopOfVisibleActive(existing.appId)
            }
            expandedAppId = existing.appId
            requestScrollFocus(to: existing.appId)
            return
        }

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
        // Assign stagedApp before expandedAppId so expandedAppId.didSet does not clear it.
        stagedApp = entry
        expandedAppId = entry.appId
        requestScrollFocus(to: entry.appId)
    }

    func displayRxBps(for app: AppTrafficEntry) -> UInt64 {
        displayAppRates[app.appId]?.rx ?? app.rxBps
    }

    func displayTxBps(for app: AppTrafficEntry) -> UInt64 {
        displayAppRates[app.appId]?.tx ?? app.txBps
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

        var nextSmoothed: [String: (rx: Double, tx: Double)] = [:]
        var nextAppRates: [String: DisplayRate] = [:]
        nextSmoothed.reserveCapacity(snapshot.apps.count)
        nextAppRates.reserveCapacity(snapshot.apps.count)
        let nowSec = Date().timeIntervalSince1970

        for app in snapshot.apps {
            var state = smoothedAppRates[app.appId] ?? (rx: 0.0, tx: 0.0)
            let appRx = filterRate(raw: app.rxBps, smoothed: &state.rx, threshold: threshold, reset: resetSmoothing)
            let appTx = filterRate(raw: app.txBps, smoothed: &state.tx, threshold: threshold, reset: resetSmoothing)
            nextSmoothed[app.appId] = state
            nextAppRates[app.appId] = DisplayRate(rx: appRx, tx: appTx)

            if (appRx &+ appTx) > 0 {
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

        smoothedAppRates = nextSmoothed
        if displayAppRates != nextAppRates {
            displayAppRates = nextAppRates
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

    private func computeVisibleActiveIds(from ordered: [AppTrafficEntry]) -> [String] {
        let unblocked = ordered.filter { !$0.isBlocked }
        let activeCount = unblocked.filter {
            (displayRxBps(for: $0) &+ displayTxBps(for: $0)) > 0
        }.count
        let targetCount = min(unblocked.count, max(activeMinimumVisibleCount, activeCount))
        var ids = unblocked.prefix(targetCount).map(\.appId)
        if let expanded = expandedAppId,
           unblocked.contains(where: { $0.appId == expanded }),
           !ids.contains(expanded) {
            ids.append(expanded)
        }
        return ids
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

        let needsInitialVisible = visibleActiveAppIds.isEmpty && snapshot.apps.contains(where: { !$0.isBlocked })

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

        // Freeze visible active slots while user interacts so rows never jump out from under the cursor.
        var mergedVisible: [String] = []
        mergedVisible.reserveCapacity(max(visibleActiveAppIds.count, activeMinimumVisibleCount))
        var visibleSeen = Set<String>()
        for id in visibleActiveAppIds where byId[id] != nil {
            mergedVisible.append(id)
            visibleSeen.insert(id)
        }
        if let expanded = expandedAppId, byId[expanded] != nil, !visibleSeen.contains(expanded) {
            mergedVisible.append(expanded)
            visibleSeen.insert(expanded)
        }
        if mergedVisible.count < activeMinimumVisibleCount {
            for id in merged where !visibleSeen.contains(id) && byId[id]?.isBlocked != true {
                mergedVisible.append(id)
                visibleSeen.insert(id)
                if mergedVisible.count >= activeMinimumVisibleCount {
                    break
                }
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

        if let staged = stagedApp, byId[staged.appId] == nil {
            let matchesQuery = query.isEmpty
                || staged.name.lowercased().contains(query)
                || staged.appId.lowercased().contains(query)
            if matchesQuery {
                result.insert(staged, at: 0)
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
        guard isDaemonConnected else {
            daemonActionMessage = .requiresDaemon
            onOpenSettings?()
            return
        }
        let wasStaged = (stagedApp?.appId == appId)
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
                        if blocked && self.selectedFilter != .blocked {
                            self.selectedFilter = .blocked
                        } else if isLimitedRule && self.selectedFilter == .blocked {
                            self.selectedFilter = .limited
                        } else if self.selectedFilter == .active && !blocked {
                            self.promoteToTopOfVisibleActive(appId)
                        }
                        self.requestScrollFocus(to: appId)
                    }
                }
            }
        }
    }

    var hasAnyRules: Bool {
        snapshot.apps.contains { $0.rule?.hasActiveLimit == true }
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
