import Darwin
import Foundation

final class DaemonClient: @unchecked Sendable {
    private let socketPath: String
    private var fd: Int32 = -1
    private let lock = NSLock()
    private var readBuffer = Data()

    init(socketPath: String = "/var/run/nnshaper.sock") {
        self.socketPath = socketPath
    }

    deinit {
        disconnect()
    }

    func disconnect() {
        lock.lock()
        defer { lock.unlock() }
        closeLocked()
    }

    private func closeLocked() {
        if fd >= 0 {
            Darwin.close(fd)
            fd = -1
        }
        readBuffer.removeAll(keepingCapacity: false)
    }

    private func connectLocked() -> Bool {
        if fd >= 0 {
            return true
        }
        guard FileManager.default.fileExists(atPath: socketPath) else {
            return false
        }

        let sock = Darwin.socket(AF_UNIX, SOCK_STREAM, 0)
        guard sock >= 0 else {
            return false
        }

        var yes: Int32 = 1
        setsockopt(sock, SOL_SOCKET, SO_NOSIGPIPE, &yes, socklen_t(MemoryLayout<Int32>.size))

        var tv = timeval(tv_sec: 1, tv_usec: 500_000)
        setsockopt(sock, SOL_SOCKET, SO_RCVTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))
        setsockopt(sock, SOL_SOCKET, SO_SNDTIMEO, &tv, socklen_t(MemoryLayout<timeval>.size))

        var addr = sockaddr_un()
        addr.sun_family = sa_family_t(AF_UNIX)
        let pathBytes = socketPath.utf8CString
        let maxLen = MemoryLayout.size(ofValue: addr.sun_path)
        guard pathBytes.count <= maxLen else {
            Darwin.close(sock)
            return false
        }

        withUnsafeMutableBytes(of: &addr.sun_path) { rawBuf in
            rawBuf.initializeMemory(as: UInt8.self, repeating: 0)
            for (idx, byte) in pathBytes.enumerated() {
                rawBuf[idx] = UInt8(bitPattern: byte)
            }
        }

        let addrLen = socklen_t(MemoryLayout<sockaddr_un>.size)
        let res = withUnsafePointer(to: &addr) { ptr in
            ptr.withMemoryRebound(to: sockaddr.self, capacity: 1) { saPtr in
                Darwin.connect(sock, saPtr, addrLen)
            }
        }

        if res != 0 {
            Darwin.close(sock)
            return false
        }

        fd = sock
        return true
    }

    func sendRaw(_ payload: [String: Any]) -> DaemonResponse? {
        lock.lock()
        defer { lock.unlock() }

        guard connectLocked(),
              var data = try? JSONSerialization.data(withJSONObject: payload)
        else {
            closeLocked()
            return nil
        }
        data.append(0x0A) // '\n'

        let wroteAll = data.withUnsafeBytes { rawBuf -> Bool in
            guard let base = rawBuf.baseAddress else { return false }
            var total = 0
            while total < rawBuf.count {
                let n = Darwin.write(fd, base.advanced(by: total), rawBuf.count - total)
                if n <= 0 {
                    return false
                }
                total += n
            }
            return true
        }

        guard wroteAll else {
            closeLocked()
            return nil
        }

        var tmp = [UInt8](repeating: 0, count: 16384)
        while true {
            if let newlineIdx = readBuffer.firstIndex(of: 0x0A) {
                let lineData = readBuffer.subdata(in: 0..<newlineIdx)
                readBuffer.removeSubrange(0...newlineIdx)
                return try? JSONDecoder().decode(DaemonResponse.self, from: lineData)
            }
            let n = Darwin.read(fd, &tmp, tmp.count)
            if n <= 0 {
                closeLocked()
                return nil
            }
            readBuffer.append(tmp, count: n)
        }
    }

    func getSnapshot() -> DaemonSnapshot? {
        sendRaw(["cmd": "get_snapshot"])?.snapshot
    }

    @discardableResult
    func setRule(appId: String, downloadLimitBps: UInt64?, uploadLimitBps: UInt64?, blocked: Bool) -> Bool {
        var req: [String: Any] = [
            "cmd": "set_rule",
            "app_id": appId,
            "blocked": blocked,
        ]
        req["download_limit_bps"] = downloadLimitBps ?? NSNull()
        req["upload_limit_bps"] = uploadLimitBps ?? NSNull()
        return sendRaw(req)?.ok == true
    }

    @discardableResult
    func setGlobalRule(downloadLimitBps: UInt64?, uploadLimitBps: UInt64?) -> Bool {
        var req: [String: Any] = [
            "cmd": "set_global_rule",
        ]
        req["download_limit_bps"] = downloadLimitBps ?? NSNull()
        req["upload_limit_bps"] = uploadLimitBps ?? NSNull()
        return sendRaw(req)?.ok == true
    }

    @discardableResult
    func resetAll() -> Bool {
        sendRaw(["cmd": "reset_all"])?.ok == true
    }

    @discardableResult
    func setEnabled(_ enabled: Bool) -> Bool {
        sendRaw(["cmd": "set_enabled", "enabled": enabled])?.ok == true
    }

    func getTrafficStats(range: StatsRange, appKey: String?, topN: Int = 100) -> TrafficStatsResponse? {
        var req: [String: Any] = [
            "cmd": "get_traffic_stats",
            "range": range.rawValue,
            "top_n": topN,
        ]
        if let appKey, !appKey.isEmpty {
            req["app_key"] = appKey
        }
        return sendRaw(req)?.stats
    }

    @discardableResult
    func clearTrafficHistory(appKey: String?) -> Bool {
        var req: [String: Any] = [
            "cmd": "clear_traffic_history",
        ]
        if let appKey, !appKey.isEmpty {
            req["app_key"] = appKey
        }
        return sendRaw(req)?.ok == true
    }
}
