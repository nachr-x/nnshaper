import Foundation

struct GlobalRule: Codable, Equatable {
    var downloadLimitBps: UInt64?
    var uploadLimitBps: UInt64?

    enum CodingKeys: String, CodingKey {
        case downloadLimitBps = "download_limit_bps"
        case uploadLimitBps = "upload_limit_bps"
    }

    var hasActiveLimit: Bool {
        downloadLimitBps != nil || uploadLimitBps != nil
    }
}

struct AppRule: Codable, Equatable {
    let appId: String
    var downloadLimitBps: UInt64?
    var uploadLimitBps: UInt64?
    var blocked: Bool

    enum CodingKeys: String, CodingKey {
        case appId = "app_id"
        case downloadLimitBps = "download_limit_bps"
        case uploadLimitBps = "upload_limit_bps"
        case blocked
    }

    var hasActiveLimit: Bool {
        blocked || downloadLimitBps != nil || uploadLimitBps != nil
    }
}

struct SpeedPoint: Codable, Equatable {
    let rxBps: UInt64
    let txBps: UInt64

    enum CodingKeys: String, CodingKey {
        case rxBps = "rx_bps"
        case txBps = "tx_bps"
    }
}

struct AppTrafficEntry: Codable, Identifiable, Equatable {
    let appId: String
    let name: String
    let bundlePath: String?
    let rxBps: UInt64
    let txBps: UInt64
    let sessionRxBytes: UInt64
    let sessionTxBytes: UInt64
    let pids: [Int32]
    let activePortsCount: Int
    let rule: AppRule?
    let lastActiveUnixMs: UInt64?

    var id: String { appId }

    enum CodingKeys: String, CodingKey {
        case appId = "app_id"
        case name
        case bundlePath = "bundle_path"
        case rxBps = "rx_bps"
        case txBps = "tx_bps"
        case sessionRxBytes = "session_rx_bytes"
        case sessionTxBytes = "session_tx_bytes"
        case pids
        case activePortsCount = "active_ports_count"
        case rule
        case lastActiveUnixMs = "last_active_unix_ms"
    }

    var isBlocked: Bool { rule?.blocked == true }
    var isLimited: Bool {
        guard let r = rule else { return false }
        return !r.blocked && (r.downloadLimitBps != nil || r.uploadLimitBps != nil)
    }
}

struct DaemonSnapshot: Codable, Equatable {
    let primaryInterface: String
    let globalRxBps: UInt64
    let globalTxBps: UInt64
    let sessionRxBytes: UInt64
    let sessionTxBytes: UInt64
    let shaperEnabled: Bool
    let shaperAvailable: Bool
    let history: [SpeedPoint]
    let apps: [AppTrafficEntry]
    let globalRule: GlobalRule?

    enum CodingKeys: String, CodingKey {
        case primaryInterface = "primary_interface"
        case globalRxBps = "global_rx_bps"
        case globalTxBps = "global_tx_bps"
        case sessionRxBytes = "session_rx_bytes"
        case sessionTxBytes = "session_tx_bytes"
        case shaperEnabled = "shaper_enabled"
        case shaperAvailable = "shaper_available"
        case history
        case apps
        case globalRule = "global_rule"
    }

    static var empty: DaemonSnapshot {
        DaemonSnapshot(
            primaryInterface: "--",
            globalRxBps: 0,
            globalTxBps: 0,
            sessionRxBytes: 0,
            sessionTxBytes: 0,
            shaperEnabled: false,
            shaperAvailable: false,
            history: Array(repeating: SpeedPoint(rxBps: 0, txBps: 0), count: 60),
            apps: [],
            globalRule: nil
        )
    }
}

struct DaemonResponse: Codable {
    let ok: Bool
    let error: String?
    let version: String?
    let shaperAvailable: Bool?
    let enabled: Bool?
    let snapshot: DaemonSnapshot?
    let stats: TrafficStatsResponse?

    enum CodingKeys: String, CodingKey {
        case ok
        case error
        case version
        case shaperAvailable = "shaper_available"
        case enabled
        case snapshot
        case stats
    }
}

enum StatsRange: String, Codable, CaseIterable, Identifiable {
    case today = "today"
    case days7 = "days7"
    case days30 = "days30"
    case thisMonth = "this_month"
    case months12 = "months12"
    case allTime = "all_time"

    var id: String { rawValue }

    func title(in lang: ResolvedLanguage) -> String {
        switch self {
        case .today: return L10n.statsRangeToday(lang)
        case .days7: return L10n.statsRangeDays7(lang)
        case .days30: return L10n.statsRangeDays30(lang)
        case .thisMonth: return L10n.statsRangeThisMonth(lang)
        case .months12: return L10n.statsRangeMonths12(lang)
        case .allTime: return L10n.statsRangeAllTime(lang)
        }
    }
}

enum StatsSortField: String, CaseIterable, Identifiable {
    case total
    case download
    case upload

    var id: String { rawValue }

    func title(in lang: ResolvedLanguage) -> String {
        switch self {
        case .total: return L10n.statsSortTotal(lang)
        case .download: return L10n.download(lang)
        case .upload: return L10n.upload(lang)
        }
    }
}

struct TrafficBucket: Codable, Equatable, Identifiable {
    let label: String
    let bucketKey: String
    let rxBytes: UInt64
    let txBytes: UInt64

    var id: String { bucketKey }
    var totalBytes: UInt64 { rxBytes &+ txBytes }

    enum CodingKeys: String, CodingKey {
        case label
        case bucketKey = "bucket_key"
        case rxBytes = "rx_bytes"
        case txBytes = "tx_bytes"
    }
}

struct AppStatsEntry: Codable, Equatable, Identifiable {
    let appId: String
    let appKey: String
    let name: String
    let bundlePath: String?
    let rxBytes: UInt64
    let txBytes: UInt64
    let lastSeenUnixMs: UInt64

    var id: String { appKey }
    var totalBytes: UInt64 { rxBytes &+ txBytes }

    enum CodingKeys: String, CodingKey {
        case appId = "app_id"
        case appKey = "app_key"
        case name
        case bundlePath = "bundle_path"
        case rxBytes = "rx_bytes"
        case txBytes = "tx_bytes"
        case lastSeenUnixMs = "last_seen_unix_ms"
    }
}

struct TrafficStatsResponse: Codable, Equatable {
    let range: StatsRange
    let granularity: String
    let selectedAppKey: String?
    let selectedAppName: String?
    let totalRxBytes: UInt64
    let totalTxBytes: UInt64
    let appsTotalRxBytes: UInt64
    let appsTotalTxBytes: UInt64
    let buckets: [TrafficBucket]
    let apps: [AppStatsEntry]

    var totalBytes: UInt64 { totalRxBytes &+ totalTxBytes }
    var appsTotalBytes: UInt64 { appsTotalRxBytes &+ appsTotalTxBytes }

    enum CodingKeys: String, CodingKey {
        case range
        case granularity
        case selectedAppKey = "selected_app_key"
        case selectedAppName = "selected_app_name"
        case totalRxBytes = "total_rx_bytes"
        case totalTxBytes = "total_tx_bytes"
        case appsTotalRxBytes = "apps_total_rx_bytes"
        case appsTotalTxBytes = "apps_total_tx_bytes"
        case buckets
        case apps
    }
}

struct ScrollFocusRequest: Equatable {
    let appId: String
    let token: Int
}

enum BlockProtection {
    case none
    case critical
    case selfApp
}

enum AppBlockGuard {
    private static let criticalMacIds: Set<String> = [
        "bin:mdnsresponder",
        "bin:configd",
        "bin:trustd",
        "bin:launchd",
    ]

    static func protection(for appId: String) -> BlockProtection {
        let lower = appId.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if lower == "bin:nnshaperd" || lower == "bin:nnshaper" || lower.hasSuffix("/nnshaper.app") {
            return .selfApp
        }
        if criticalMacIds.contains(lower) {
            return .critical
        }
        return .none
    }
}

enum AppIdentityResolver {
    struct ResolvedApp: Equatable {
        let appId: String
        let name: String
        let bundlePath: String?
    }

    /// Mirrors `daemon/src/process.rs::resolve_app_identity`, resolving symlinks first
    /// (e.g. `/Applications/Safari.app` -> `/System/Cryptexes/App/System/Applications/Safari.app`).
    static func resolve(url: URL) -> ResolvedApp? {
        let resolvedURL = url.resolvingSymlinksInPath().standardizedFileURL
        let path = resolvedURL.path.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !path.isEmpty else { return nil }

        var accumulated = ""
        for part in resolvedURL.pathComponents {
            if part == "/" {
                accumulated = "/"
                continue
            }
            if !accumulated.hasSuffix("/") && !accumulated.isEmpty {
                accumulated.append("/")
            }
            accumulated.append(part)

            if part.hasSuffix(".app") && part.count > 4 {
                return ResolvedApp(
                    appId: accumulated,
                    name: String(part.dropLast(4)),
                    bundlePath: accumulated
                )
            }
        }

        let fileName = resolvedURL.lastPathComponent
        guard !fileName.isEmpty, fileName != "/" else { return nil }
        return ResolvedApp(
            appId: "bin:\(fileName)",
            name: fileName,
            bundlePath: nil
        )
    }
}

enum SpeedUnit: String, CaseIterable, Identifiable {
    case bytesPerSec = "MB/s"
    case bitsPerSec = "Mbps"

    var id: String { rawValue }
}

enum MenuBarNoiseThreshold: UInt64, CaseIterable, Identifiable {
    case off = 0
    case kb1 = 1024

    var id: UInt64 { rawValue }

    var label: String {
        label(in: .en)
    }

    func label(in lang: ResolvedLanguage) -> String {
        switch self {
        case .off: return L10n.noiseOff(lang)
        case .kb1: return "1 KB/s"
        }
    }
}

enum AppFilterTab: String, CaseIterable, Identifiable {
    case active = "Active"
    case limited = "Limited"
    case blocked = "Blocked"

    var id: String { rawValue }

    func title(in lang: ResolvedLanguage) -> String {
        switch self {
        case .active: return L10n.tabActive(lang)
        case .limited: return L10n.tabLimited(lang)
        case .blocked: return L10n.tabBlocked(lang)
        }
    }
}

enum SpeedFormatter {
    static func formatRate(_ bytesPerSec: UInt64, unit: SpeedUnit = .bytesPerSec) -> String {
        switch unit {
        case .bytesPerSec:
            if bytesPerSec == 0 {
                return "0 B/s"
            }
            let val = Double(bytesPerSec)
            if val < 1024 {
                return String(format: "%.0f B/s", val)
            } else if val < 1024 * 1024 {
                return String(format: "%.0f KB/s", val / 1024.0)
            } else if val < 1024 * 1024 * 1024 {
                return String(format: "%.1f MB/s", val / (1024.0 * 1024.0))
            } else {
                return String(format: "%.2f GB/s", val / (1024.0 * 1024.0 * 1024.0))
            }
        case .bitsPerSec:
            if bytesPerSec == 0 {
                return "0 bps"
            }
            let bits = Double(bytesPerSec) * 8.0
            if bits < 1_000 {
                return String(format: "%.0f bps", bits)
            } else if bits < 1_000_000 {
                return String(format: "%.0f Kbps", bits / 1_000.0)
            } else if bits < 1_000_000_000 {
                return String(format: "%.1f Mbps", bits / 1_000_000.0)
            } else {
                return String(format: "%.2f Gbps", bits / 1_000_000_000.0)
            }
        }
    }

    static func formatLimitBadgeRate(_ bytesPerSec: UInt64, unit: SpeedUnit) -> String {
        switch unit {
        case .bytesPerSec:
            if bytesPerSec == 0 {
                return "0 B/s"
            }
            let val = Double(bytesPerSec)
            if val < 1024 {
                return "\(formatCleanDecimal(val, maxDecimals: 0)) B/s"
            } else if val < 1024 * 1024 {
                return "\(formatCleanDecimal(val / 1024.0, maxDecimals: 0)) KB/s"
            } else if val < 1024 * 1024 * 1024 {
                return "\(formatCleanDecimal(val / (1024.0 * 1024.0), maxDecimals: 1)) MB/s"
            } else {
                return "\(formatCleanDecimal(val / (1024.0 * 1024.0 * 1024.0), maxDecimals: 2)) GB/s"
            }
        case .bitsPerSec:
            if bytesPerSec == 0 {
                return "0 bps"
            }
            let bits = Double(bytesPerSec) * 8.0
            if bits < 1_000 {
                return "\(formatCleanDecimal(bits, maxDecimals: 0)) bps"
            } else if bits < 1_000_000 {
                return "\(formatCleanDecimal(bits / 1_000.0, maxDecimals: 0)) Kbps"
            } else if bits < 1_000_000_000 {
                return "\(formatCleanDecimal(bits / 1_000_000.0, maxDecimals: 1)) Mbps"
            } else {
                return "\(formatCleanDecimal(bits / 1_000_000_000.0, maxDecimals: 2)) Gbps"
            }
        }
    }

    private static func formatCleanDecimal(_ value: Double, maxDecimals: Int) -> String {
        if maxDecimals <= 0 {
            return String(format: "%.0f", value)
        }
        let formatted = String(format: "%.\(maxDecimals)f", value)
        guard formatted.contains(".") else { return formatted }
        var trimmed = formatted
        while trimmed.hasSuffix("0") {
            trimmed.removeLast()
        }
        if trimmed.hasSuffix(".") {
            trimmed.removeLast()
        }
        return trimmed
    }

    static func formatMenuBarRate(
        _ bytesPerSec: UInt64,
        unit: SpeedUnit = .bytesPerSec,
        threshold: MenuBarNoiseThreshold = .kb1
    ) -> String {
        switch unit {
        case .bytesPerSec:
            if bytesPerSec == 0 {
                return threshold != .off ? "0 KB/s" : "0 B/s"
            }
            return formatCompactMenuBarValue(
                Double(bytesPerSec),
                kiloBase: 1024.0,
                units: ("B/s", "KB/s", "MB/s", "GB/s")
            )
        case .bitsPerSec:
            if bytesPerSec == 0 {
                return threshold != .off ? "0 Kbps" : "0 bps"
            }
            return formatCompactMenuBarValue(
                Double(bytesPerSec) * 8.0,
                kiloBase: 1_000.0,
                units: ("bps", "Kbps", "Mbps", "Gbps")
            )
        }
    }

    private static func formatCompactMenuBarValue(
        _ val: Double,
        kiloBase: Double,
        units: (base: String, kilo: String, mega: String, giga: String)
    ) -> String {
        if val < 999.5 {
            return String(format: "%.0f %@", val, units.base)
        }
        let kb = val / kiloBase
        if kb < 999.5 {
            return String(format: "%.0f %@", max(1.0, kb), units.kilo)
        }
        let mb = kb / kiloBase
        if mb < 99.95 {
            return String(format: "%.1f %@", mb, units.mega)
        } else if mb < 999.5 {
            return String(format: "%.0f %@", mb, units.mega)
        }
        let gb = mb / kiloBase
        if gb < 9.995 {
            return String(format: "%.2f %@", gb, units.giga)
        } else if gb < 99.95 {
            return String(format: "%.1f %@", gb, units.giga)
        } else {
            return String(format: "%.0f %@", gb, units.giga)
        }
    }

    static func formatBytes(_ bytes: UInt64) -> String {
        let val = Double(bytes)
        let tb = 1024.0 * 1024.0 * 1024.0 * 1024.0
        if val < 1024 {
            return String(format: "%.0f B", val)
        } else if val < 1024 * 1024 {
            return String(format: "%.0f KB", val / 1024.0)
        } else if val < 1024 * 1024 * 1024 {
            return String(format: "%.1f MB", val / (1024.0 * 1024.0))
        } else if val < tb {
            return String(format: "%.2f GB", val / (1024.0 * 1024.0 * 1024.0))
        } else {
            return String(format: "%.2f TB", val / tb)
        }
    }
}

enum LimitDirection: String, Equatable {
    case download
    case upload
}

struct ThrottlePreset: Identifiable, Equatable {
    let label: String
    let bps: UInt64?
    var id: String { label }
}

struct LimitEditorTarget: Equatable {
    let appId: String
    let direction: LimitDirection
}

enum CustomInputParseResult: Equatable {
    case unlimited
    case invalid
    case exceedsMax(maxLabel: String)
    case valid(UInt64)
}

enum CustomInputError: Equatable {
    case invalid
    case exceedsMax(String)
}

enum ThrottleScale {
    private static let t0: Double = 0.0
    private static let t1: Double = 0.22
    private static let t2: Double = 0.58
    private static let t3: Double = 0.80
    private static let t4: Double = 0.94
    private static let unlimitedT: Double = 0.98

    private static func breakpoints(for unit: SpeedUnit) -> (Double, Double, Double, Double, Double) {
        switch unit {
        case .bytesPerSec:
            // Bytes/sec: 100 KB/s -> 1 MB/s -> 20 MB/s -> 100 MB/s -> 250 MB/s
            return (
                100.0 * 1024.0,
                1024.0 * 1024.0,
                20.0 * 1024.0 * 1024.0,
                100.0 * 1024.0 * 1024.0,
                250.0 * 1024.0 * 1024.0
            )
        case .bitsPerSec:
            // Bits/sec: 1 Mbps -> 10 Mbps -> 100 Mbps -> 500 Mbps -> 2000 Mbps
            return (1_000_000.0, 10_000_000.0, 100_000_000.0, 500_000_000.0, 2_000_000_000.0)
        }
    }

    private static func piecewiseValue(
        t: Double,
        v0: Double,
        v1: Double,
        v2: Double,
        v3: Double,
        v4: Double
    ) -> Double {
        let clampedT = max(t0, min(t4, t))
        if clampedT <= t1 {
            let ratio = (clampedT - t0) / (t1 - t0)
            return v0 + (v1 - v0) * ratio
        } else if clampedT <= t2 {
            let ratio = (clampedT - t1) / (t2 - t1)
            return v1 + (v2 - v1) * ratio
        } else if clampedT <= t3 {
            let ratio = (clampedT - t2) / (t3 - t2)
            return v2 + (v3 - v2) * ratio
        } else {
            let ratio = (clampedT - t3) / (t4 - t3)
            return v3 + (v4 - v3) * ratio
        }
    }

    private static func inversePiecewiseT(
        v: Double,
        v0: Double,
        v1: Double,
        v2: Double,
        v3: Double,
        v4: Double
    ) -> Double {
        if v <= v0 {
            return t0
        }
        if v >= v4 {
            return t4
        }
        if v <= v1 {
            return t0 + ((v - v0) / (v1 - v0)) * (t1 - t0)
        } else if v <= v2 {
            return t1 + ((v - v1) / (v2 - v1)) * (t2 - t1)
        } else if v <= v3 {
            return t2 + ((v - v2) / (v3 - v2)) * (t3 - t2)
        } else {
            return t3 + ((v - v3) / (v4 - v3)) * (t4 - t3)
        }
    }

    /// Converts slider value [0.0, 1.0] to bytes/sec using a 4-segment piecewise linear scale
    /// with a plateau at [0.94, 0.98) on the max limit, or returns nil if >= 0.98 (unlimited).
    static func bpsFromSlider(_ t: Double, unit: SpeedUnit) -> UInt64? {
        if t >= unlimitedT {
            return nil
        }
        let (v0, v1, v2, v3, v4) = breakpoints(for: unit)
        let raw = piecewiseValue(t: t, v0: v0, v1: v1, v2: v2, v3: v3, v4: v4)

        switch unit {
        case .bytesPerSec:
            let step: Double
            if raw < 1024.0 * 1024.0 {
                step = 50.0 * 1024.0           // 50 KB/s
            } else if raw < 5.0 * 1024.0 * 1024.0 {
                step = 512.0 * 1024.0          // 0.5 MB/s
            } else if raw < 20.0 * 1024.0 * 1024.0 {
                step = 1024.0 * 1024.0         // 1 MB/s
            } else if raw < 100.0 * 1024.0 * 1024.0 {
                step = 5.0 * 1024.0 * 1024.0   // 5 MB/s
            } else {
                step = 10.0 * 1024.0 * 1024.0  // 10 MB/s
            }
            var rounded = (raw / step).rounded() * step
            // 1000 KB/s (from 50 KB/s step) snaps cleanly to 1 MB/s (1024 KB/s)
            if raw < 1024.0 * 1024.0 && rounded >= 1000.0 * 1024.0 {
                rounded = 1024.0 * 1024.0
            }
            return UInt64(max(v0, min(v4, rounded)))

        case .bitsPerSec:
            let bitStep: Double
            if raw < 10_000_000.0 {
                bitStep = 500_000.0            // 0.5 Mbps
            } else if raw < 100_000_000.0 {
                bitStep = 5_000_000.0          // 5 Mbps
            } else if raw < 500_000_000.0 {
                bitStep = 10_000_000.0         // 10 Mbps
            } else {
                bitStep = 50_000_000.0         // 50 Mbps
            }
            let roundedBits = max(v0, min(v4, (raw / bitStep).rounded() * bitStep))
            return UInt64((roundedBits / 8.0).rounded())
        }
    }

    static func sliderFromBps(_ bps: UInt64?, unit: SpeedUnit) -> Double {
        guard let bps else { return 1.0 }
        let (v0, v1, v2, v3, v4) = breakpoints(for: unit)
        let metricVal = (unit == .bytesPerSec) ? Double(bps) : Double(bps) * 8.0
        return inversePiecewiseT(v: metricVal, v0: v0, v1: v1, v2: v2, v3: v3, v4: v4)
    }

    static let minLimitBps: UInt64 = 1024

    static func maxLimitBps(for unit: SpeedUnit) -> UInt64 {
        switch unit {
        case .bytesPerSec:
            return 250 * 1024 * 1024 // 250 MB/s (2,097,152 Kbit/s < INT32_MAX bit/s)
        case .bitsPerSec:
            return 250_000_000       // 2000 Mbps / 2.00 Gbps (2,000,000 Kbit/s < INT32_MAX bit/s)
        }
    }

    static func maxLimitLabel(for unit: SpeedUnit) -> String {
        switch unit {
        case .bytesPerSec:
            return "250 MB/s"
        case .bitsPerSec:
            return "2000 Mbps"
        }
    }

    static func presetOptions(for unit: SpeedUnit) -> [ThrottlePreset] {
        switch unit {
        case .bytesPerSec:
            return [
                ThrottlePreset(label: "250 KB/s", bps: 250 * 1024),
                ThrottlePreset(label: "1 MB/s", bps: 1024 * 1024),
                ThrottlePreset(label: "5 MB/s", bps: 5 * 1024 * 1024),
                ThrottlePreset(label: "20 MB/s", bps: 20 * 1024 * 1024),
                ThrottlePreset(label: "∞", bps: nil),
            ]
        case .bitsPerSec:
            return [
                ThrottlePreset(label: "2 Mbps", bps: 250_000),
                ThrottlePreset(label: "10 Mbps", bps: 1_250_000),
                ThrottlePreset(label: "50 Mbps", bps: 6_250_000),
                ThrottlePreset(label: "200 Mbps", bps: 25_000_000),
                ThrottlePreset(label: "∞", bps: nil),
            ]
        }
    }

    static func parseCustomRateInput(_ text: String, speedUnit: SpeedUnit) -> CustomInputParseResult {
        let cleaned = text.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if cleaned.isEmpty
            || cleaned == "0"
            || cleaned == "none"
            || cleaned == "unlimited"
            || cleaned == "off"
            || cleaned == "无限制"
            || cleaned == "不限速" {
            return .unlimited
        }

        let nsRange = NSRange(cleaned.startIndex..<cleaned.endIndex, in: cleaned)
        guard let regex = try? NSRegularExpression(pattern: #"^(\d+(?:\.\d+)?)\s*([a-z/]*)$"#),
              let match = regex.firstMatch(in: cleaned, range: nsRange),
              let numRange = Range(match.range(at: 1), in: cleaned),
              let suffixRange = Range(match.range(at: 2), in: cleaned),
              let num = Double(cleaned[numRange]),
              num.isFinite,
              num > 0 else {
            return .invalid
        }

        let suffix = String(cleaned[suffixRange])
        let defaultSuffix = (speedUnit == .bytesPerSec) ? "mb/s" : "mbps"
        let rawBps: Double
        if suffix.isEmpty || suffix == defaultSuffix {
            rawBps = (speedUnit == .bytesPerSec)
                ? num * 1024.0 * 1024.0
                : (num * 1_000_000.0) / 8.0
        } else {
            switch suffix {
            case "kb/s", "kb", "k":
                rawBps = num * 1024.0
            case "mb/s", "mb", "m":
                rawBps = num * 1024.0 * 1024.0
            case "gb/s", "gb", "g":
                rawBps = num * 1024.0 * 1024.0 * 1024.0
            case "kbps":
                rawBps = (num * 1_000.0) / 8.0
            case "mbps":
                rawBps = (num * 1_000_000.0) / 8.0
            case "gbps":
                rawBps = (num * 1_000_000_000.0) / 8.0
            case "b/s", "b":
                rawBps = num
            default:
                return .invalid
            }
        }

        guard rawBps.isFinite else {
            return .invalid
        }
        let rounded = rawBps.rounded()
        if rounded > Double(maxLimitBps(for: speedUnit)) {
            return .exceedsMax(maxLabel: maxLimitLabel(for: speedUnit))
        }
        let clamped = max(Double(minLimitBps), rounded)
        return .valid(UInt64(clamped))
    }

    static func prefillCustomText(for bps: UInt64?, speedUnit: SpeedUnit) -> String {
        guard let bps, bps > 0 else {
            return ""
        }
        return SpeedFormatter.formatLimitBadgeRate(bps, unit: speedUnit)
    }
}
