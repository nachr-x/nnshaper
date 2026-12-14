import Foundation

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

struct DisplayRate: Equatable {
    let rx: UInt64
    let tx: UInt64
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
    }

    static var empty: DaemonSnapshot {
        DaemonSnapshot(
            primaryInterface: "en0",
            globalRxBps: 0,
            globalTxBps: 0,
            sessionRxBytes: 0,
            sessionTxBytes: 0,
            shaperEnabled: false,
            shaperAvailable: false,
            history: Array(repeating: SpeedPoint(rxBps: 0, txBps: 0), count: 60),
            apps: []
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

    enum CodingKeys: String, CodingKey {
        case ok
        case error
        case version
        case shaperAvailable = "shaper_available"
        case enabled
        case snapshot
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
    case kb5 = 5120
    case kb10 = 10240

    var id: UInt64 { rawValue }

    var label: String {
        switch self {
        case .off: return "Off"
        case .kb1: return "1 KB/s"
        case .kb5: return "5 KB/s"
        case .kb10: return "10 KB/s"
        }
    }
}

enum AppFilterTab: String, CaseIterable, Identifiable {
    case active = "Active"
    case limited = "Limited"
    case blocked = "Blocked"

    var id: String { rawValue }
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

    static func formatDisplayRate(
        _ bytesPerSec: UInt64,
        unit: SpeedUnit = .bytesPerSec,
        threshold: MenuBarNoiseThreshold = .kb1
    ) -> String {
        if bytesPerSec == 0 && threshold != .off {
            return unit == .bytesPerSec ? "0 KB/s" : "0 Kbps"
        }
        return formatRate(bytesPerSec, unit: unit)
    }

    static func formatBytes(_ bytes: UInt64) -> String {
        let val = Double(bytes)
        if val < 1024 {
            return String(format: "%.0f B", val)
        } else if val < 1024 * 1024 {
            return String(format: "%.0f KB", val / 1024.0)
        } else if val < 1024 * 1024 * 1024 {
            return String(format: "%.1f MB", val / (1024.0 * 1024.0))
        } else {
            return String(format: "%.2f GB", val / (1024.0 * 1024.0 * 1024.0))
        }
    }
}

enum ThrottleScale {
    struct Preset: Identifiable, Equatable {
        let id: String
        let label: String
        let bytesPerSec: UInt64?
    }

    static let presets: [Preset] = [
        Preset(id: "250k", label: "250 KB/s", bytesPerSec: 250 * 1024),
        Preset(id: "1m", label: "1 MB/s", bytesPerSec: 1024 * 1024),
        Preset(id: "5m", label: "5 MB/s", bytesPerSec: 5 * 1024 * 1024),
        Preset(id: "inf", label: "∞", bytesPerSec: nil),
    ]

    static let minBps: Double = 50 * 1024          // 50 KB/s
    static let maxBps: Double = 50 * 1024 * 1024   // 50 MB/s

    /// Converts slider value [0.0, 1.0] to bytes/sec, or nil if >= 0.98 (unlimited).
    static func bpsFromSlider(_ t: Double) -> UInt64? {
        if t >= 0.98 {
            return nil
        }
        let norm = max(0.0, min(1.0, t / 0.98))
        let val = minBps * pow(maxBps / minBps, norm)
        // Round to clean 10 KB/s or 100 KB/s steps
        if val < 1024 * 1024 {
            let step = 10.0 * 1024.0
            return UInt64((val / step).rounded() * step)
        } else {
            let step = 100.0 * 1024.0
            return UInt64((val / step).rounded() * step)
        }
    }

    static func sliderFromBps(_ bps: UInt64?) -> Double {
        guard let bps else { return 1.0 }
        let clamped = max(minBps, min(maxBps, Double(bps)))
        let norm = log(clamped / minBps) / log(maxBps / minBps)
        return norm * 0.98
    }
}
