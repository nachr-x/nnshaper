use std::collections::{HashMap, VecDeque};
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use windows::core::{GUID, PCWSTR, PWSTR};
use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetBestRoute2, GetIfTable2, IF_TYPE_IEEE80211, IF_TYPE_SOFTWARE_LOOPBACK,
    IF_TYPE_TUNNEL, MIB_IF_ROW2, MIB_IF_TABLE2, MIB_IPFORWARD_ROW2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN, SOCKADDR_INET};
use windows::Win32::System::Diagnostics::Etw::{
    CloseTrace, ControlTraceW, EnableTraceEx2, OpenTraceW, ProcessTrace, StartTraceW,
    CONTROLTRACE_HANDLE, EVENT_CONTROL_CODE_ENABLE_PROVIDER, EVENT_RECORD,
    EVENT_TRACE_CONTROL_FLUSH, EVENT_TRACE_CONTROL_STOP, EVENT_TRACE_LOGFILEW,
    EVENT_TRACE_PROPERTIES, EVENT_TRACE_REAL_TIME_MODE, PROCESS_TRACE_MODE_EVENT_RECORD,
    PROCESS_TRACE_MODE_REAL_TIME, PROCESSTRACE_HANDLE, WNODE_FLAG_TRACED_GUID,
};

use crate::process::{self, app_id_key, AppIdentity};
use crate::protocol::{AppTrafficEntry, DaemonSnapshot, SpeedPoint};
use crate::shaper::ShaperEngine;
use crate::stats::StatsStore;

const HISTORY_LEN: usize = 60;
const STALE_APP_TTL_MS: u64 = 15_000;
const MAX_SNAPSHOT_APPS: usize = 50;
const MAX_TRACKED_APPS: usize = 200;
const MAX_PID_CACHE: usize = 4096;

const ETW_SESSION_NAME: &str = "nnShaperDaemonEtw";
// Microsoft-Windows-Kernel-Network: {7DD42A49-5329-4832-8DFD-43D979153A88}
const KERNEL_NETWORK_GUID: GUID = GUID::from_u128(0x7DD42A49_5329_4832_8DFD_43D979153A88);
const TCPIP_GUID: GUID = GUID::from_u128(0x9A280AC0_C8E0_11D1_84E2_00C04FB998A2);
const UDPIP_GUID: GUID = GUID::from_u128(0xBF3A50C5_A9C9_4988_A005_2DF0B7C80F80);
const KERNEL_NETWORK_KEYWORD_IPV4: u64 = 0x10;
const KERNEL_NETWORK_KEYWORD_IPV6: u64 = 0x20;
const TRACE_LEVEL_INFORMATION: u8 = 4;

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[derive(Debug)]
struct AppCounters {
    identity: AppIdentity,
    rx_bps: u64,
    tx_bps: u64,
    session_rx_bytes: u64,
    session_tx_bytes: u64,
    pids: Vec<i32>,
    last_active_unix_ms: u64,
}

#[derive(Default)]
struct EtwAccumulator {
    /// app_id_key -> (identity, rx_bytes, tx_bytes, pids)
    deltas: HashMap<String, (AppIdentity, u64, u64, Vec<i32>)>,
    /// Immediate first-sight PID identity cache so short-lived processes never lose their name.
    pid_cache: HashMap<u32, AppIdentity>,
}

static ETW_ACCUM: OnceLock<Mutex<EtwAccumulator>> = OnceLock::new();

unsafe extern "system" fn etw_event_callback(record: *mut EVENT_RECORD) {
    if record.is_null() {
        return;
    }
    let rec = &*record;
    let prov = rec.EventHeader.ProviderId;
    let is_kn = prov == KERNEL_NETWORK_GUID;
    if !is_kn && prov != TCPIP_GUID && prov != UDPIP_GUID {
        return;
    }
    let ev_id = rec.EventHeader.EventDescriptor.Id;
    let opcode = rec.EventHeader.EventDescriptor.Opcode;
    let code = if is_kn && ev_id != 0 {
        ev_id
    } else {
        opcode as u16
    };
    let is_tx = matches!(code, 10 | 26 | 42 | 58);
    let is_rx = matches!(code, 11 | 27 | 43 | 59);
    if !is_tx && !is_rx {
        return;
    }
    if rec.UserData.is_null() || rec.UserDataLength < 8 {
        return;
    }
    let data = std::slice::from_raw_parts(rec.UserData as *const u8, rec.UserDataLength as usize);
    let pid = u32::from_ne_bytes([data[0], data[1], data[2], data[3]]);
    let size = u32::from_ne_bytes([data[4], data[5], data[6], data[7]]) as u64;
    if size == 0 || pid == 0 {
        return;
    }

    let Some(mtx) = ETW_ACCUM.get() else {
        return;
    };

    // Fast path: check cache first.
    let cached_ident = mtx.lock().ok().and_then(|acc| acc.pid_cache.get(&pid).cloned());
    let ident = match cached_ident {
        Some(id) => id,
        None => {
            // Resolve outside the lock so OpenProcess/VerQueryValue never blocks sampling.
            let resolved = process::query_process_image(pid)
                .and_then(|p| process::resolve_app_identity(&p))
                .unwrap_or_else(|| AppIdentity {
                    app_id: format!("pid:{pid}"),
                    name: format!("pid:{pid}"),
                    bundle_path: None,
                });
            if let Ok(mut acc) = mtx.lock() {
                if acc.pid_cache.len() >= MAX_PID_CACHE {
                    acc.pid_cache.clear();
                }
                acc.pid_cache.insert(pid, resolved.clone());
            }
            resolved
        }
    };

    let key = app_id_key(&ident.app_id);
    if let Ok(mut acc) = mtx.lock() {
        let entry = acc
            .deltas
            .entry(key)
            .or_insert_with(|| (ident, 0, 0, Vec::new()));
        if is_rx {
            entry.1 += size;
        } else {
            entry.2 += size;
        }
        let pid_i32 = pid as i32;
        if !entry.3.contains(&pid_i32) && entry.3.len() < 32 {
            entry.3.push(pid_i32);
        }
    }
}

fn build_etw_props(name_len_bytes: usize) -> Vec<u8> {
    let props_size = size_of::<EVENT_TRACE_PROPERTIES>();
    let total_size = props_size + name_len_bytes + 2;
    let mut buf = vec![0u8; total_size];
    unsafe {
        let p = &mut *(buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES);
        p.Wnode.BufferSize = total_size as u32;
        p.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        p.Wnode.ClientContext = 1; // QPC
        p.BufferSize = 64; // 64 KB buffers for lower latency
        p.FlushTimer = 1; // 1s max flush timer
        p.LogFileMode = EVENT_TRACE_REAL_TIME_MODE;
        p.LoggerNameOffset = props_size as u32;
    }
    buf
}

fn control_etw(session_name: &[u16], code: windows::Win32::System::Diagnostics::Etw::EVENT_TRACE_CONTROL) {
    let mut buf = build_etw_props(session_name.len() * 2);
    unsafe {
        let p = buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES;
        let _ = ControlTraceW(
            CONTROLTRACE_HANDLE { Value: 0 },
            PCWSTR(session_name.as_ptr()),
            p,
            code,
        );
    }
}

pub struct EtwSessionGuard {
    session_name_w: Vec<u16>,
    thread: Option<JoinHandle<()>>,
}

impl EtwSessionGuard {
    pub fn stop(&mut self) {
        control_etw(&self.session_name_w, EVENT_TRACE_CONTROL_STOP);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

impl Drop for EtwSessionGuard {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn start_etw_collector() -> Option<EtwSessionGuard> {
    let _ = ETW_ACCUM.set(Mutex::new(EtwAccumulator::default()));
    let session_name_w = to_wide_null(ETW_SESSION_NAME);
    control_etw(&session_name_w, EVENT_TRACE_CONTROL_STOP);

    let mut props_buf = build_etw_props(session_name_w.len() * 2);
    let mut handle = CONTROLTRACE_HANDLE { Value: 0 };
    let rc = unsafe {
        StartTraceW(
            &mut handle,
            PCWSTR(session_name_w.as_ptr()),
            props_buf.as_mut_ptr() as *mut EVENT_TRACE_PROPERTIES,
        )
    };
    if rc != ERROR_SUCCESS {
        eprintln!("nnshaperd etw: StartTraceW failed: code {}", rc.0);
        return None;
    }

    let enable_rc = unsafe {
        EnableTraceEx2(
            handle,
            &KERNEL_NETWORK_GUID,
            EVENT_CONTROL_CODE_ENABLE_PROVIDER.0,
            TRACE_LEVEL_INFORMATION,
            KERNEL_NETWORK_KEYWORD_IPV4 | KERNEL_NETWORK_KEYWORD_IPV6,
            0,
            0,
            None,
        )
    };
    if enable_rc != ERROR_SUCCESS {
        eprintln!("nnshaperd etw: EnableTraceEx2 failed: code {}", enable_rc.0);
        control_etw(&session_name_w, EVENT_TRACE_CONTROL_STOP);
        return None;
    }

    let trace_name = session_name_w.clone();
    let thread = std::thread::spawn(move || unsafe {
        let mut name_mut = trace_name;
        let mut logfile: EVENT_TRACE_LOGFILEW = zeroed();
        logfile.LoggerName = PWSTR(name_mut.as_mut_ptr());
        logfile.Anonymous1.ProcessTraceMode =
            PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
        logfile.Anonymous2.EventRecordCallback = Some(etw_event_callback);

        let h: PROCESSTRACE_HANDLE = OpenTraceW(&mut logfile);
        if h.Value == u64::MAX {
            eprintln!("nnshaperd etw: OpenTraceW failed");
            return;
        }
        let handles = [h];
        let _ = ProcessTrace(&handles, None, None);
        let _ = CloseTrace(h);
    });

    Some(EtwSessionGuard {
        session_name_w,
        thread: Some(thread),
    })
}

fn find_primary_if_index() -> Option<u32> {
    unsafe {
        let mut dst: SOCKADDR_INET = zeroed();
        dst.Ipv4 = SOCKADDR_IN {
            sin_family: AF_INET,
            sin_port: 0,
            sin_addr: std::mem::transmute([8u8, 8, 8, 8]),
            sin_zero: [0; 8],
        };
        let mut best_route: MIB_IPFORWARD_ROW2 = zeroed();
        let mut best_src: SOCKADDR_INET = zeroed();
        if GetBestRoute2(None, 0, None, &dst, 0, &mut best_route, &mut best_src) == ERROR_SUCCESS {
            Some(best_route.InterfaceIndex)
        } else {
            None
        }
    }
}

fn sample_global_if_bytes() -> (String, u64, u64) {
    let primary_idx = find_primary_if_index();
    unsafe {
        let mut table_ptr: *mut MIB_IF_TABLE2 = null_mut();
        if GetIfTable2(&mut table_ptr) != ERROR_SUCCESS || table_ptr.is_null() {
            return ("--".to_string(), 0, 0);
        }
        let table = &*table_ptr;
        let rows = std::slice::from_raw_parts(table.Table.as_ptr(), table.NumEntries as usize);
        let take_row = |row: &MIB_IF_ROW2| -> (String, u64, u64) {
            let alias_end = row
                .Alias
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(row.Alias.len());
            let name = String::from_utf16_lossy(&row.Alias[..alias_end]);
            (name, row.InOctets, row.OutOctets)
        };

        let mut chosen = None;
        if let Some(pidx) = primary_idx {
            if let Some(row) = rows.iter().find(|r| r.InterfaceIndex == pidx) {
                chosen = Some(take_row(row));
            }
        }
        if chosen.is_none() {
            for row in rows {
                if row.OperStatus != IfOperStatusUp {
                    continue;
                }
                if row.Type == IF_TYPE_SOFTWARE_LOOPBACK || row.Type == IF_TYPE_TUNNEL {
                    continue;
                }
                if row.Type == 6 || row.Type == IF_TYPE_IEEE80211 {
                    chosen = Some(take_row(row));
                    break;
                }
            }
        }
        FreeMibTable(table_ptr as *const c_void);
        chosen.unwrap_or_else(|| ("--".to_string(), 0, 0))
    }
}

#[derive(Debug)]
pub struct MonitorState {
    pub primary_interface: String,
    pub global_rx_bps: u64,
    pub global_tx_bps: u64,
    pub session_rx_bytes: u64,
    pub session_tx_bytes: u64,
    pub history: VecDeque<SpeedPoint>,
    /// app_id_key -> AppCounters
    apps: HashMap<String, AppCounters>,
    stats: Option<Arc<StatsStore>>,
}

impl MonitorState {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self::new_inner(None)
    }

    pub fn with_stats(stats: Arc<StatsStore>) -> Self {
        Self::new_inner(Some(stats))
    }

    fn new_inner(stats: Option<Arc<StatsStore>>) -> Self {
        let mut history = VecDeque::with_capacity(HISTORY_LEN);
        for _ in 0..HISTORY_LEN {
            history.push_back(SpeedPoint {
                rx_bps: 0,
                tx_bps: 0,
            });
        }
        let (primary_interface, _, _) = sample_global_if_bytes();
        Self {
            primary_interface,
            global_rx_bps: 0,
            global_tx_bps: 0,
            session_rx_bytes: 0,
            session_tx_bytes: 0,
            history,
            apps: HashMap::new(),
            stats,
        }
    }

    pub fn commit_sample(
        &mut self,
        iface_name: String,
        grx_bps: u64,
        gtx_bps: u64,
        deltas: HashMap<String, (AppIdentity, u64, u64, Vec<i32>)>,
    ) {
        self.primary_interface = iface_name;
        self.global_rx_bps = grx_bps;
        self.global_tx_bps = gtx_bps;
        self.session_rx_bytes = self.session_rx_bytes.saturating_add(grx_bps);
        self.session_tx_bytes = self.session_tx_bytes.saturating_add(gtx_bps);
        if grx_bps > 0 || gtx_bps > 0 {
            if let Some(ref stats) = self.stats {
                stats.record_global(grx_bps, gtx_bps);
            }
        }

        if self.history.len() >= HISTORY_LEN {
            self.history.pop_front();
        }
        self.history.push_back(SpeedPoint {
            rx_bps: grx_bps,
            tx_bps: gtx_bps,
        });

        let now_ms = now_unix_ms();

        // Decay all existing apps' instant rates.
        for counter in self.apps.values_mut() {
            counter.rx_bps = 0;
            counter.tx_bps = 0;
        }

        for (key, (ident, drx, dtx, pids)) in deltas {
            if drx > 0 || dtx > 0 {
                if let Some(ref stats) = self.stats {
                    stats.record_app(&ident, drx, dtx, now_ms);
                }
            }
            let entry = self.apps.entry(key).or_insert_with(|| AppCounters {
                identity: ident.clone(),
                rx_bps: 0,
                tx_bps: 0,
                session_rx_bytes: 0,
                session_tx_bytes: 0,
                pids: Vec::new(),
                last_active_unix_ms: now_ms,
            });
            // Prefer real resolved name over fallback pid:N if available.
            if entry.identity.bundle_path.is_none() && ident.bundle_path.is_some() {
                entry.identity = ident;
            }
            entry.rx_bps = drx;
            entry.tx_bps = dtx;
            entry.session_rx_bytes = entry.session_rx_bytes.saturating_add(drx);
            entry.session_tx_bytes = entry.session_tx_bytes.saturating_add(dtx);
            if !pids.is_empty() {
                entry.pids = pids;
            }
            if drx > 0 || dtx > 0 {
                entry.last_active_unix_ms = now_ms;
            }
        }

        // Prune stale apps if table grows large.
        if self.apps.len() > MAX_TRACKED_APPS {
            self.apps
                .retain(|_, c| now_ms.saturating_sub(c.last_active_unix_ms) <= STALE_APP_TTL_MS * 4);
        }
    }

    pub fn to_snapshot(&self, shaper: &ShaperEngine) -> DaemonSnapshot {
        let now_ms = now_unix_ms();
        let mut by_key: HashMap<String, AppTrafficEntry> = HashMap::new();

        for (key, c) in &self.apps {
            let rule = shaper
                .rules
                .values()
                .find(|r| app_id_key(&r.app_id) == *key)
                .cloned();
            let active = c.rx_bps > 0
                || c.tx_bps > 0
                || now_ms.saturating_sub(c.last_active_unix_ms) <= STALE_APP_TTL_MS;
            if !active && rule.is_none() {
                continue;
            }
            let active_ports_count = shaper
                .active_ports_by_app
                .iter()
                .find(|(k, _)| app_id_key(k) == *key)
                .map(|(_, &v)| v)
                .unwrap_or(0);

            by_key.insert(
                key.clone(),
                AppTrafficEntry {
                    app_id: rule
                        .as_ref()
                        .map(|r| r.app_id.clone())
                        .unwrap_or_else(|| c.identity.app_id.clone()),
                    name: c.identity.name.clone(),
                    bundle_path: c.identity.bundle_path.clone(),
                    rx_bps: c.rx_bps,
                    tx_bps: c.tx_bps,
                    session_rx_bytes: c.session_rx_bytes,
                    session_tx_bytes: c.session_tx_bytes,
                    pids: c.pids.clone(),
                    active_ports_count,
                    rule,
                    last_active_unix_ms: c.last_active_unix_ms,
                },
            );
        }

        // Ensure offline ruled apps always appear in the snapshot.
        for rule in shaper.rules.values() {
            let key = app_id_key(&rule.app_id);
            by_key.entry(key).or_insert_with(|| {
                let ident = process::resolve_app_identity(&rule.app_id).unwrap_or_else(|| {
                    AppIdentity {
                        app_id: rule.app_id.clone(),
                        name: process::exe_basename(&rule.app_id).to_string(),
                        bundle_path: Some(rule.app_id.clone()),
                    }
                });
                AppTrafficEntry {
                    app_id: rule.app_id.clone(),
                    name: ident.name,
                    bundle_path: ident.bundle_path,
                    rx_bps: 0,
                    tx_bps: 0,
                    session_rx_bytes: 0,
                    session_tx_bytes: 0,
                    pids: Vec::new(),
                    active_ports_count: 0,
                    rule: Some(rule.clone()),
                    last_active_unix_ms: 0,
                }
            });
        }

        let mut apps: Vec<AppTrafficEntry> = by_key.into_values().collect();
        apps.sort_by(|a, b| {
            let a_rule = a.rule.is_some();
            let b_rule = b.rule.is_some();
            let a_total = a.rx_bps + a.tx_bps;
            let b_total = b.rx_bps + b.tx_bps;
            b_rule
                .cmp(&a_rule)
                .then_with(|| b_total.cmp(&a_total))
                .then_with(|| b.last_active_unix_ms.cmp(&a.last_active_unix_ms))
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        if apps.len() > MAX_SNAPSHOT_APPS {
            apps.truncate(MAX_SNAPSHOT_APPS);
        }

        DaemonSnapshot {
            primary_interface: self.primary_interface.clone(),
            global_rx_bps: self.global_rx_bps,
            global_tx_bps: self.global_tx_bps,
            session_rx_bytes: self.session_rx_bytes,
            session_tx_bytes: self.session_tx_bytes,
            shaper_enabled: shaper.enabled,
            shaper_available: shaper.available,
            history: self.history.iter().cloned().collect(),
            apps,
            global_rule: shaper.global_rule.clone(),
        }
    }
}

pub fn spawn_interface_sampler(
    monitor: Arc<Mutex<MonitorState>>,
    shaper: Arc<Mutex<ShaperEngine>>,
    stats_store: Arc<StatsStore>,
    running: Arc<AtomicBool>,
    etw_session_name: Option<String>,
) -> JoinHandle<()> {
    let etw_name_w = etw_session_name.map(|s| to_wide_null(&s));
    std::thread::spawn(move || {
        let (_, mut prev_rx, mut prev_tx) = sample_global_if_bytes();

        while running.load(Ordering::Relaxed) {
            // Sleep 900ms, flush ETW buffers, sleep 100ms, then sample aligned totals.
            for _ in 0..9 {
                if !running.load(Ordering::Relaxed) {
                    return;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            if let Some(ref name_w) = etw_name_w {
                control_etw(name_w, EVENT_TRACE_CONTROL_FLUSH);
            }
            std::thread::sleep(Duration::from_millis(100));
            if !running.load(Ordering::Relaxed) {
                return;
            }

            let (iface, cur_rx, cur_tx) = sample_global_if_bytes();
            let grx = cur_rx.saturating_sub(prev_rx);
            let gtx = cur_tx.saturating_sub(prev_tx);
            prev_rx = cur_rx;
            prev_tx = cur_tx;

            let deltas = ETW_ACCUM
                .get()
                .and_then(|mtx| mtx.lock().ok())
                .map(|mut acc| std::mem::take(&mut acc.deltas))
                .unwrap_or_default();

            if let Ok(mut mon) = monitor.lock() {
                mon.commit_sample(iface, grx, gtx, deltas);
            }
            if let Ok(mut shp) = shaper.lock() {
                shp.refresh_port_counts();
            }
            stats_store.maybe_flush();
        }
    })
}

pub fn etw_session_name_if_active(guard: &Option<EtwSessionGuard>) -> Option<String> {
    guard.as_ref().map(|_| ETW_SESSION_NAME.to_string())
}
