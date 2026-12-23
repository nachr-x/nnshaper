import Darwin
import Foundation
import SystemConfiguration

/// Non-root fallback monitor (`getifaddrs` + `nettop` + `proc_pidpath`) used when `nnshaperd` is not installed.
final class LocalMonitor: @unchecked Sendable {
    private struct AppCounters {
        let appId: String
        let name: String
        let bundlePath: String?
        var rxBps: UInt64 = 0
        var txBps: UInt64 = 0
        var sessionRx: UInt64 = 0
        var sessionTx: UInt64 = 0
        var pids: [Int32] = []
        var lastSeen = Date()
        var lastActiveUnixMs: UInt64 = 0
    }

    private let lock = NSLock()
    private var prevIfBytes: (rx: UInt64, tx: UInt64)?
    private var prevIfTime = Date()
    private var primaryInterface = "--"
    private var globalRxBps: UInt64 = 0
    private var globalTxBps: UInt64 = 0
    private var sessionRxBytes: UInt64 = 0
    private var sessionTxBytes: UInt64 = 0
    private var history: [SpeedPoint] = Array(repeating: SpeedPoint(rxBps: 0, txBps: 0), count: 60)
    private var apps: [String: AppCounters] = [:]

    private var nettopProcess: Process?
    private var isCollecting = false

    func startNettopIfNeeded() {
        lock.lock()
        if isCollecting {
            lock.unlock()
            return
        }
        isCollecting = true
        lock.unlock()

        DispatchQueue.global(qos: .utility).async { [weak self] in
            self?.runNettopLoop()
        }
    }

    func stopNettop() {
        lock.lock()
        isCollecting = false
        let proc = nettopProcess
        nettopProcess = nil
        lock.unlock()
        proc?.terminate()
    }

    func sampleSnapshot() -> DaemonSnapshot {
        let now = Date()
        if let current = readGlobalIfBytes() {
            lock.lock()
            primaryInterface = current.primaryIf
            if let prev = prevIfBytes {
                let dt = max(0.1, now.timeIntervalSince(prevIfTime))
                let dRx = current.rx >= prev.rx ? current.rx - prev.rx : 0
                let dTx = current.tx >= prev.tx ? current.tx - prev.tx : 0
                globalRxBps = UInt64(Double(dRx) / dt)
                globalTxBps = UInt64(Double(dTx) / dt)
                sessionRxBytes &+= dRx
                sessionTxBytes &+= dTx
                history.removeFirst()
                history.append(SpeedPoint(rxBps: globalRxBps, txBps: globalTxBps))
            }
            prevIfBytes = (current.rx, current.tx)
            prevIfTime = now
            lock.unlock()
        }

        lock.lock()
        let appEntries: [AppTrafficEntry] = apps.values
            .filter { $0.rxBps > 0 || $0.txBps > 0 || $0.sessionRx > 0 || $0.sessionTx > 0 }
            .map {
                AppTrafficEntry(
                    appId: $0.appId,
                    name: $0.name,
                    bundlePath: $0.bundlePath,
                    rxBps: $0.rxBps,
                    txBps: $0.txBps,
                    sessionRxBytes: $0.sessionRx,
                    sessionTxBytes: $0.sessionTx,
                    pids: $0.pids,
                    activePortsCount: 0,
                    rule: nil,
                    lastActiveUnixMs: $0.lastActiveUnixMs
                )
            }
            .sorted {
                let lhs = $0.rxBps &+ $0.txBps
                let rhs = $1.rxBps &+ $1.txBps
                if lhs != rhs { return lhs > rhs }
                let lhsLru = $0.lastActiveUnixMs ?? 0
                let rhsLru = $1.lastActiveUnixMs ?? 0
                if lhsLru != rhsLru { return lhsLru > rhsLru }
                let lhsSession = $0.sessionRxBytes &+ $0.sessionTxBytes
                let rhsSession = $1.sessionRxBytes &+ $1.sessionTxBytes
                if lhsSession != rhsSession { return lhsSession > rhsSession }
                return $0.name < $1.name
            }
            .prefix(50)
            .map { $0 }

        let snap = DaemonSnapshot(
            primaryInterface: primaryInterface,
            globalRxBps: globalRxBps,
            globalTxBps: globalTxBps,
            sessionRxBytes: sessionRxBytes,
            sessionTxBytes: sessionTxBytes,
            shaperEnabled: false,
            shaperAvailable: false,
            history: history,
            apps: appEntries,
            globalRule: nil
        )
        lock.unlock()
        return snap
    }

    private func runNettopLoop() {
        while true {
            lock.lock()
            let active = isCollecting
            lock.unlock()
            if !active { break }

            runSingleNettopSession()

            lock.lock()
            let stillActive = isCollecting
            lock.unlock()
            if stillActive {
                Thread.sleep(forTimeInterval: 1.5)
            }
        }
    }

    private func runSingleNettopSession() {
        var masterFd: Int32 = -1
        var slaveFd: Int32 = -1
        guard Darwin.openpty(&masterFd, &slaveFd, nil, nil, nil) == 0,
              masterFd >= 0,
              slaveFd >= 0
        else {
            if masterFd >= 0 { Darwin.close(masterFd) }
            if slaveFd >= 0 { Darwin.close(slaveFd) }
            return
        }

        var tio = termios()
        if Darwin.tcgetattr(slaveFd, &tio) == 0 {
            tio.c_lflag &= ~tcflag_t(ECHO)
            tio.c_oflag &= ~tcflag_t(ONLCR)
            _ = Darwin.tcsetattr(slaveFd, TCSANOW, &tio)
        }
        let masterFlags = Darwin.fcntl(masterFd, F_GETFD)
        if masterFlags >= 0 {
            _ = Darwin.fcntl(masterFd, F_SETFD, masterFlags | FD_CLOEXEC)
        }

        defer {
            Darwin.close(masterFd)
        }

        let slaveHandle = FileHandle(fileDescriptor: slaveFd, closeOnDealloc: true)
        let stdinPipe = Pipe()
        let proc = Process()
        proc.executableURL = URL(fileURLWithPath: "/usr/bin/nettop")
        proc.arguments = ["-P", "-L", "0", "-s", "1", "-n", "-d", "-J", "bytes_in,bytes_out"]
        proc.standardInput = stdinPipe
        proc.standardOutput = slaveHandle
        proc.standardError = FileHandle.nullDevice

        do {
            try proc.run()
        } catch {
            try? slaveHandle.close()
            try? stdinPipe.fileHandleForWriting.close()
            return
        }
        try? slaveHandle.close()

        lock.lock()
        nettopProcess = proc
        lock.unlock()

        var buffer = Data()
        var tmp = [UInt8](repeating: 0, count: 8192)
        var headerCount = 0
        var hasPendingRows = false
        var lastCommit = Date()
        var batch: [String: (name: String, bundle: String?, rx: UInt64, tx: UInt64, pids: [Int32])] = [:]

        func commitPending() {
            let now = Date()
            let dt = max(0.2, now.timeIntervalSince(lastCommit))
            lastCommit = now
            let finished = batch
            batch.removeAll(keepingCapacity: true)
            hasPendingRows = false
            // Sample 1 (between header 1 and header 2) is cumulative since boot;
            // discard its byte counters and only apply delta samples (headerCount >= 2).
            if headerCount >= 2 {
                applyBatch(finished, elapsed: dt)
            }
        }

        while true {
            lock.lock()
            let stillActive = isCollecting
            lock.unlock()
            if !stillActive { break }

            var pfd = pollfd(fd: masterFd, events: Int16(POLLIN), revents: 0)
            let timeoutMs: Int32 = hasPendingRows ? 50 : 200
            let pollRet = Darwin.poll(&pfd, 1, timeoutMs)
            if pollRet == 0 || (pollRet < 0 && errno == EINTR) {
                if hasPendingRows {
                    commitPending()
                }
                continue
            }
            if pollRet < 0 {
                break
            }

            let n = Darwin.read(masterFd, &tmp, tmp.count)
            if n <= 0 {
                break
            }
            buffer.append(tmp, count: n)

            while let nl = buffer.firstIndex(of: 0x0A) {
                let lineData = buffer.subdata(in: 0..<nl)
                buffer.removeSubrange(0...nl)
                guard let line = String(data: lineData, encoding: .utf8)?.trimmingCharacters(in: .whitespacesAndNewlines),
                      !line.isEmpty
                else { continue }

                if line.hasPrefix(",") {
                    if hasPendingRows {
                        commitPending()
                    }
                    headerCount += 1
                    continue
                }

                let parts = line.split(separator: ",", omittingEmptySubsequences: false)
                guard parts.count >= 3 else { continue }
                let procField = String(parts[0])
                guard let dotIdx = procField.lastIndex(of: ".") else { continue }
                let label = String(procField[..<dotIdx])
                guard let pid = Int32(procField[procField.index(after: dotIdx)...]) else { continue }
                let rx = UInt64(parts[1].trimmingCharacters(in: .whitespaces)) ?? 0
                let tx = UInt64(parts[2].trimmingCharacters(in: .whitespaces)) ?? 0

                let ident = resolveIdentity(pid: pid, fallbackName: label)
                if var existing = batch[ident.appId] {
                    existing.rx &+= rx
                    existing.tx &+= tx
                    if !existing.pids.contains(pid) { existing.pids.append(pid) }
                    batch[ident.appId] = existing
                } else {
                    batch[ident.appId] = (ident.name, ident.bundlePath, rx, tx, [pid])
                }
                hasPendingRows = true
            }
        }

        try? stdinPipe.fileHandleForWriting.close()
        proc.terminate()
        proc.waitUntilExit()
    }

    private func applyBatch(_ batch: [String: (name: String, bundle: String?, rx: UInt64, tx: UInt64, pids: [Int32])], elapsed: Double) {
        let now = Date()
        let nowMs = UInt64(max(0, now.timeIntervalSince1970 * 1000))
        let scale = 1.0 / elapsed

        lock.lock()
        for key in apps.keys {
            apps[key]?.rxBps = 0
            apps[key]?.txBps = 0
        }

        for (appId, item) in batch {
            var counter = apps[appId] ?? AppCounters(appId: appId, name: item.name, bundlePath: item.bundle)
            counter.rxBps = UInt64(Double(item.rx) * scale)
            counter.txBps = UInt64(Double(item.tx) * scale)
            counter.sessionRx &+= item.rx
            counter.sessionTx &+= item.tx
            if item.rx > 0 || item.tx > 0 {
                counter.lastActiveUnixMs = nowMs
            }
            if !item.pids.isEmpty {
                counter.pids = item.pids
            }
            counter.lastSeen = now
            apps[appId] = counter
        }

        apps = apps.filter { _, val in
            val.sessionRx > 0 || val.sessionTx > 0 || now.timeIntervalSince(val.lastSeen) < 15
        }
        lock.unlock()
    }

    private func resolveIdentity(pid: Int32, fallbackName: String) -> (appId: String, name: String, bundlePath: String?) {
        var buf = [CChar](repeating: 0, count: 4096)
        let len = proc_pidpath(pid, &buf, UInt32(buf.count))
        if len > 0 {
            let path = String(cString: buf)
            var current = ""
            for component in path.split(separator: "/") {
                current += "/\(component)"
                if component.hasSuffix(".app") && component.count > 4 {
                    let name = String(component.dropLast(4))
                    return (current, name, current)
                }
            }
            let base = URL(fileURLWithPath: path).lastPathComponent
            if !base.isEmpty {
                return ("bin:\(base)", base, nil)
            }
        }
        return ("bin:\(fallbackName)", fallbackName, nil)
    }

    private func readPrimaryInterfaceFromSystemConfig() -> String? {
        guard let store = SCDynamicStoreCreate(nil, "nnShaper" as CFString, nil, nil) else {
            return nil
        }
        let keys = ["State:/Network/Global/IPv4", "State:/Network/Global/IPv6"]
        for key in keys {
            if let dict = SCDynamicStoreCopyValue(store, key as CFString) as? [String: Any],
               let iface = dict["PrimaryInterface"] as? String,
               !iface.isEmpty {
                return iface
            }
        }
        return nil
    }

    private func readGlobalIfBytes() -> (rx: UInt64, tx: UInt64, primaryIf: String)? {
        guard let list = if_nameindex() else {
            return nil
        }
        defer { if_freenameindex(list) }

        let excludedPrefixes = ["lo", "awdl", "llw", "anpi", "anri", "bridge", "gif", "stf", "utun", "ap", "nan", "XHC"]
        var totalRx: UInt64 = 0
        var totalTx: UInt64 = 0
        var bestEnBytes: UInt64 = 0
        var bestIf = ""

        var idx = 0
        while list[idx].if_index != 0 {
            defer { idx += 1 }
            guard let namePtr = list[idx].if_name else { continue }
            let name = String(cString: namePtr)
            if excludedPrefixes.contains(where: { name.hasPrefix($0) }) { continue }

            var ifmd = ifmibdata()
            var len = MemoryLayout<ifmibdata>.size
            var mib: [Int32] = [CTL_NET, PF_LINK, NETLINK_GENERIC, IFMIB_IFDATA, Int32(bitPattern: list[idx].if_index), IFDATA_GENERAL]
            guard sysctl(&mib, UInt32(mib.count), &ifmd, &len, nil, 0) == 0 else { continue }

            let flags = Int32(bitPattern: ifmd.ifmd_flags)
            if (flags & IFF_LOOPBACK) != 0 { continue }
            if (flags & (IFF_UP | IFF_RUNNING)) != (IFF_UP | IFF_RUNNING) { continue }

            let rx = ifmd.ifmd_data.ifi_ibytes
            let tx = ifmd.ifmd_data.ifi_obytes
            totalRx &+= rx
            totalTx &+= tx

            let sum = rx &+ tx
            if name.hasPrefix("en") {
                if bestIf.isEmpty || sum > bestEnBytes {
                    bestEnBytes = sum
                    bestIf = name
                }
            } else if bestIf.isEmpty {
                bestIf = name
            }
        }

        let resolvedIf = readPrimaryInterfaceFromSystemConfig() ?? (bestIf.isEmpty ? "--" : bestIf)
        return (totalRx, totalTx, resolvedIf)
    }
}
