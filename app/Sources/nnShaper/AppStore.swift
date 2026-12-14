import AppKit
import Foundation
import ServiceManagement

@MainActor
final class AppStore: ObservableObject {
    @Published var snapshot: DaemonSnapshot = .empty
    @Published var isDaemonConnected: Bool = false
    @Published var selectedFilter: AppFilterTab = .active
    @Published var searchText: String = ""
    @Published var expandedAppId: String?
    @Published var hoveredAppId: String?
    @Published var draftDlSlider: [String: Double] = [:]
    @Published var draftUlSlider: [String: Double] = [:]
    @Published var speedUnit: SpeedUnit {
        didSet {
            UserDefaults.standard.set(speedUnit.rawValue, forKey: "nnshaper.speedUnit")
        }
    }
    @Published var launchAtLogin: Bool = false
    @Published var isManagingDaemon: Bool = false
    @Published var daemonActionMessage: String?

    var onOpenSettings: (() -> Void)?

    private let daemonClient = DaemonClient()
    private let localMonitor = LocalMonitor()
    private let workerQueue = DispatchQueue(label: "dev.nachr.nnshaper.poll", qos: .utility)
    private var timer: Timer?

    init() {
        let savedUnit = UserDefaults.standard.string(forKey: "nnshaper.speedUnit")
        self.speedUnit = SpeedUnit(rawValue: savedUnit ?? "") ?? .bytesPerSec
        self.launchAtLogin = (SMAppService.mainApp.status == .enabled)
    }

    func start() {
        localMonitor.startNettopIfNeeded()
        pollOnce()
        timer?.invalidate()
        timer = Timer.scheduledTimer(withTimeInterval: 1.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.pollOnce()
            }
        }
    }

    func stop() {
        timer?.invalidate()
        timer = nil
        localMonitor.stopNettop()
        daemonClient.disconnect()
    }

    private func pollOnce() {
        workerQueue.async { [weak self] in
            guard let self else { return }
            if let daemonSnap = self.daemonClient.getSnapshot() {
                DispatchQueue.main.async {
                    if !self.isDaemonConnected {
                        self.localMonitor.stopNettop()
                    }
                    self.isDaemonConnected = true
                    self.snapshot = daemonSnap
                }
            } else {
                self.localMonitor.startNettopIfNeeded()
                let fallbackSnap = self.localMonitor.sampleSnapshot()
                DispatchQueue.main.async {
                    self.isDaemonConnected = false
                    self.snapshot = fallbackSnap
                }
            }
        }
    }

    var filteredApps: [AppTrafficEntry] {
        let query = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return snapshot.apps.filter { app in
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

    func toggleMasterShaper() {
        guard isDaemonConnected else {
            onOpenSettings?()
            return
        }
        let target = !snapshot.shaperEnabled
        workerQueue.async { [weak self] in
            guard let self else { return }
            _ = self.daemonClient.setEnabled(target)
            if let snap = self.daemonClient.getSnapshot() {
                DispatchQueue.main.async {
                    self.snapshot = snap
                }
            }
        }
    }

    func setRule(appId: String, downloadLimitBps: UInt64?, uploadLimitBps: UInt64?, blocked: Bool) {
        guard isDaemonConnected else {
            daemonActionMessage = "Install the background kernel shaper daemon in Settings to apply throttling or blocking."
            onOpenSettings?()
            return
        }
        workerQueue.async { [weak self] in
            guard let self else { return }
            _ = self.daemonClient.setRule(
                appId: appId,
                downloadLimitBps: downloadLimitBps,
                uploadLimitBps: uploadLimitBps,
                blocked: blocked
            )
            if let snap = self.daemonClient.getSnapshot() {
                DispatchQueue.main.async {
                    self.snapshot = snap
                }
            }
        }
    }

    func resetAllLimits() {
        guard isDaemonConnected else { return }
        workerQueue.async { [weak self] in
            guard let self else { return }
            _ = self.daemonClient.resetAll()
            if let snap = self.daemonClient.getSnapshot() {
                DispatchQueue.main.async {
                    self.snapshot = snap
                }
            }
        }
    }

    func toggleLaunchAtLogin() {
        do {
            if launchAtLogin {
                try SMAppService.mainApp.unregister()
                launchAtLogin = false
            } else {
                try SMAppService.mainApp.register()
                launchAtLogin = true
            }
        } catch {
            daemonActionMessage = "Launch at Login update failed: \(error.localizedDescription)"
        }
    }

    func installDaemon() {
        runPrivilegedResourceScript(named: "install-daemon.sh", actionLabel: "installed & started")
    }

    func uninstallDaemon() {
        runPrivilegedResourceScript(named: "uninstall-daemon.sh", actionLabel: "uninstalled")
    }

    private func runPrivilegedResourceScript(named scriptName: String, actionLabel: String) {
        guard let scriptPath = resolveResourceScriptPath(named: scriptName) else {
            daemonActionMessage = "Could not locate \(scriptName). Run via bundled nnShaper.app or project directory."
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

            var resultMessage: String?
            do {
                try proc.run()
                proc.waitUntilExit()
                if proc.terminationStatus == 0 {
                    resultMessage = "nnshaperd \(actionLabel) successfully."
                } else {
                    let errData = errPipe.fileHandleForReading.readDataToEndOfFile()
                    let errStr = String(data: errData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines) ?? "Canceled or failed"
                    resultMessage = errStr
                }
            } catch {
                resultMessage = error.localizedDescription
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
