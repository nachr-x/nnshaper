import AppKit
import Foundation
import UniformTypeIdentifiers

@MainActor
final class StatsStore: ObservableObject {
    @Published var selectedRange: StatsRange = .today
    @Published var selectedAppKey: String? = nil
    @Published var sortBy: StatsSortField = .total
    @Published var searchText: String = ""
    @Published var hoveredBucketIndex: Int? = nil
    @Published var stats: TrafficStatsResponse? = nil
    @Published var isLoading: Bool = false
    @Published var errorMessage: String? = nil
    @Published var isConfirmingClear: Bool = false
    @Published var isDaemonConnected: Bool = false
    @Published var exportNotice: String? = nil
    @Published var exportNoticeIsError: Bool = false

    private let daemonClient = DaemonClient()
    private let workerQueue = DispatchQueue(label: "dev.nachr.nnshaper.stats", qos: .utility)
    private var timer: Timer?
    private var noticeClearTask: DispatchWorkItem?
    private var requestToken: Int = 0
    private var iconCache: [String: NSImage] = [:]

    func startAutoRefresh() {
        stopAutoRefresh()
        refresh()
        let t = Timer(timeInterval: 5.0, repeats: true) { [weak self] _ in
            Task { @MainActor [weak self] in
                self?.refresh(silent: true)
            }
        }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    func stopAutoRefresh() {
        timer?.invalidate()
        timer = nil
        hoveredBucketIndex = nil
    }

    func selectRange(_ range: StatsRange) {
        guard selectedRange != range else { return }
        selectedRange = range
        hoveredBucketIndex = nil
        refresh()
    }

    func toggleAppDrillDown(_ appKey: String) {
        if selectedAppKey == appKey {
            selectedAppKey = nil
        } else {
            selectedAppKey = appKey
        }
        hoveredBucketIndex = nil
        isConfirmingClear = false
        refresh()
    }

    func clearDrillDown() {
        guard selectedAppKey != nil else { return }
        selectedAppKey = nil
        hoveredBucketIndex = nil
        isConfirmingClear = false
        refresh()
    }

    func refresh(silent: Bool = false) {
        requestToken &+= 1
        let token = requestToken
        let range = selectedRange
        let appKey = selectedAppKey
        if !silent {
            isLoading = true
        }
        errorMessage = nil

        workerQueue.async { [weak self] in
            guard let self else { return }
            let result = self.daemonClient.getTrafficStats(range: range, appKey: appKey, topN: 100)
            DispatchQueue.main.async {
                guard token == self.requestToken else { return }
                self.isLoading = false
                if let result {
                    self.isDaemonConnected = true
                    self.stats = result
                    self.errorMessage = nil
                } else {
                    self.errorMessage = "load_failed"
                }
            }
        }
    }

    func clearHistory(appKey: String?) {
        isConfirmingClear = false
        isLoading = true
        errorMessage = nil
        let clearingSelected = (appKey != nil && appKey == selectedAppKey)

        workerQueue.async { [weak self] in
            guard let self else { return }
            let ok = self.daemonClient.clearTrafficHistory(appKey: appKey)
            DispatchQueue.main.async {
                if ok {
                    if clearingSelected || appKey == nil {
                        self.selectedAppKey = nil
                    }
                    self.hoveredBucketIndex = nil
                    self.refresh()
                } else {
                    self.isLoading = false
                    self.errorMessage = "clear_failed"
                }
            }
        }
    }

    var filteredSortedApps: [AppStatsEntry] {
        guard let list = stats?.apps else { return [] }
        let q = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let filtered = q.isEmpty
            ? list
            : list.filter {
                $0.name.lowercased().contains(q)
                    || $0.appId.lowercased().contains(q)
                    || $0.appKey.lowercased().contains(q)
            }
        return filtered.sorted { lhs, rhs in
            let lv: UInt64
            let rv: UInt64
            switch sortBy {
            case .total:
                lv = lhs.totalBytes
                rv = rhs.totalBytes
            case .download:
                lv = lhs.rxBytes
                rv = rhs.rxBytes
            case .upload:
                lv = lhs.txBytes
                rv = rhs.txBytes
            }
            if lv != rv { return lv > rv }
            return lhs.name.localizedCaseInsensitiveCompare(rhs.name) == .orderedAscending
        }
    }

    func displayName(for app: AppStatsEntry, lang: ResolvedLanguage) -> String {
        if app.appKey == "system:other" {
            return L10n.statsOtherProcesses(lang)
        }
        return app.name
    }

    func selectedDisplayName(lang: ResolvedLanguage) -> String {
        guard let key = selectedAppKey else { return L10n.statsAllApps(lang) }
        if key == "system:other" {
            return L10n.statsOtherProcesses(lang)
        }
        return stats?.selectedAppName ?? key
    }

    func icon(for app: AppStatsEntry) -> NSImage? {
        guard let path = app.bundlePath, !path.isEmpty else { return nil }
        if let cached = iconCache[path] {
            return cached
        }
        guard FileManager.default.fileExists(atPath: path) else { return nil }
        let img = NSWorkspace.shared.icon(forFile: path)
        img.size = NSSize(width: 24, height: 24)
        iconCache[path] = img
        return img
    }

    private static func csvEscape(_ field: String) -> String {
        if field.contains(",") || field.contains("\"") || field.contains("\n") || field.contains("\r") {
            return "\"" + field.replacingOccurrences(of: "\"", with: "\"\"") + "\""
        }
        return field
    }

    private static func sanitizeFilename(_ name: String) -> String {
        let allowed = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-_"))
        let cleaned = name.unicodeScalars.map { allowed.contains($0) ? Character($0) : "-" }
        let s = String(cleaned).trimmingCharacters(in: CharacterSet(charactersIn: "-"))
        return s.isEmpty ? "app" : String(s.prefix(40))
    }

    func buildCsvReport(lang: ResolvedLanguage) -> (filename: String, content: String)? {
        guard let currentStats = stats else { return nil }
        let dateFormatter = DateFormatter()
        dateFormatter.dateFormat = "yyyy-MM-dd"
        let todayStr = dateFormatter.string(from: Date())
        let rangeTitle = currentStats.range.rawValue

        if let _ = selectedAppKey {
            let appName = selectedDisplayName(lang: lang)
            var lines: [String] = ["App Name,Period,Download (Bytes),Upload (Bytes),Total (Bytes),Download,Upload,Total"]
            for b in currentStats.buckets {
                let period = currentStats.granularity == "hour"
                    ? b.bucketKey.replacingOccurrences(of: "T", with: " ") + ":00"
                    : b.bucketKey
                let row = [
                    Self.csvEscape(appName),
                    Self.csvEscape(period),
                    "\(b.rxBytes)",
                    "\(b.txBytes)",
                    "\(b.totalBytes)",
                    Self.csvEscape(SpeedFormatter.formatBytes(b.rxBytes)),
                    Self.csvEscape(SpeedFormatter.formatBytes(b.txBytes)),
                    Self.csvEscape(SpeedFormatter.formatBytes(b.totalBytes)),
                ].joined(separator: ",")
                lines.append(row)
            }
            let slug = Self.sanitizeFilename(appName)
            return ("nnshaper-stats-\(slug)-\(rangeTitle)-\(todayStr).csv", lines.joined(separator: "\n") + "\n")
        } else {
            let totalAll = max(currentStats.appsTotalBytes, 1)
            var lines: [String] = ["Range,App Name,App ID,Download (Bytes),Upload (Bytes),Total (Bytes),Download,Upload,Total,Share (%)"]
            for app in filteredSortedApps {
                let appName = displayName(for: app, lang: lang)
                let share = Double(app.totalBytes) / Double(totalAll) * 100.0
                let row = [
                    Self.csvEscape(rangeTitle),
                    Self.csvEscape(appName),
                    Self.csvEscape(app.appId),
                    "\(app.rxBytes)",
                    "\(app.txBytes)",
                    "\(app.totalBytes)",
                    Self.csvEscape(SpeedFormatter.formatBytes(app.rxBytes)),
                    Self.csvEscape(SpeedFormatter.formatBytes(app.txBytes)),
                    Self.csvEscape(SpeedFormatter.formatBytes(app.totalBytes)),
                    String(format: "%.2f", share),
                ].joined(separator: ",")
                lines.append(row)
            }
            return ("nnshaper-stats-\(rangeTitle)-\(todayStr).csv", lines.joined(separator: "\n") + "\n")
        }
    }

    func showExportNotice(_ message: String, isError: Bool) {
        noticeClearTask?.cancel()
        exportNotice = message
        exportNoticeIsError = isError
        let task = DispatchWorkItem { [weak self] in
            Task { @MainActor [weak self] in
                self?.exportNotice = nil
            }
        }
        noticeClearTask = task
        DispatchQueue.main.asyncAfter(deadline: .now() + 3.0, execute: task)
    }

    func exportCsv(lang: ResolvedLanguage) {
        guard let report = buildCsvReport(lang: lang) else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.commaSeparatedText]
        panel.canCreateDirectories = true
        panel.nameFieldStringValue = report.filename
        panel.title = L10n.statsExportCsv(lang)

        panel.begin { [weak self] response in
            Task { @MainActor [weak self] in
                guard let self, response == .OK, let url = panel.url else { return }
                let payload = "\u{FEFF}" + report.content
                do {
                    try payload.write(to: url, atomically: true, encoding: .utf8)
                    self.showExportNotice(L10n.statsExportSuccess(lang), isError: false)
                } catch {
                    self.showExportNotice(L10n.statsExportFailed(lang), isError: true)
                }
            }
        }
    }
}
