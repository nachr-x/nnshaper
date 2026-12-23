use std::cmp::Reverse;
use std::collections::{BTreeSet, BinaryHeap, HashMap, HashSet};
use std::ffi::{c_void, CString};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Media::{timeBeginPeriod, timeEndPeriod};

use crate::config::{PersistedState, STATE_SCHEMA_VERSION};
use crate::process::{
    app_id_key, exe_basename, normalize_app_id, query_process_image, snapshot_existing_ports_by_pid,
};
use crate::protocol::{AppRule, GlobalRule};
use crate::wfp::WfpBlocker;
use crate::windivert::{
    parse_packet_local_port, WinDivertAddress, WinDivertClose, WinDivertOpen, WinDivertRecv,
    WinDivertSend, WinDivertSetParam, WinDivertShutdown, INVALID_WD_HANDLE,
    WINDIVERT_EVENT_FLOW_DELETED, WINDIVERT_EVENT_FLOW_ESTABLISHED, WINDIVERT_FLAG_RECV_ONLY,
    WINDIVERT_FLAG_SNIFF, WINDIVERT_LAYER_FLOW, WINDIVERT_LAYER_NETWORK,
    WINDIVERT_PARAM_QUEUE_LENGTH, WINDIVERT_PARAM_QUEUE_SIZE, WINDIVERT_PARAM_QUEUE_TIME,
    WINDIVERT_SHUTDOWN_BOTH,
};

/// Keep identical cap with macOS so persisted rule sanitization and tests match cross-platform.
const MAX_LIMIT_BPS: u64 = 262_500_000;
const MIN_LIMIT_BPS: u64 = 1_000; // 8 Kbit/s

const MAX_PACER_QUEUE_PACKETS: usize = 2048;
const MAX_PACER_QUEUE_BYTES: usize = 4 * 1024 * 1024;
const BURST_ALLOWANCE_SECS: f64 = 0.04; // 40ms burst allowance

#[derive(Debug, Clone)]
struct RuleSetSnapshot {
    enabled: bool,
    /// app_id_key -> normalized AppRule
    rules: HashMap<String, AppRule>,
    global_rule: Option<GlobalRule>,
    version: u64,
}

#[derive(Debug, Clone, Default)]
struct ActivePortsState {
    /// app_id_key -> (tcp_ports, udp_ports) for currently active limited apps
    by_app: HashMap<String, (BTreeSet<u16>, BTreeSet<u16>)>,
    /// app_id_key -> total active port count (for UI display)
    counts: HashMap<String, usize>,
    filter_version: u64,
}

#[derive(Debug, Clone, Copy)]
struct DirectionLimit {
    app_key_hash: u64,
    rate_bps: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum BucketKey {
    Global,
    App(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScheduleDecision {
    Immediate,
    Delay(Instant),
    Drop,
}

#[derive(Default)]
struct PortThrottleMap {
    /// (proto, local_port) -> inbound download limit
    dl: HashMap<(u8, u16), DirectionLimit>,
    /// (proto, local_port) -> outbound upload limit
    ul: HashMap<(u8, u16), DirectionLimit>,
    global_dl_bps: Option<f64>,
    global_ul_bps: Option<f64>,
}

struct BucketState {
    next_available: Instant,
}

struct ScheduledPacket {
    release_at: Instant,
    seq: u64,
    data: Vec<u8>,
    addr: WinDivertAddress,
}

impl PartialEq for ScheduledPacket {
    fn eq(&self, other: &Self) -> bool {
        self.release_at == other.release_at && self.seq == other.seq
    }
}
impl Eq for ScheduledPacket {}
impl PartialOrd for ScheduledPacket {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for ScheduledPacket {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.release_at
            .cmp(&other.release_at)
            .then_with(|| self.seq.cmp(&other.seq))
    }
}

struct PacerQueue {
    heap: BinaryHeap<Reverse<ScheduledPacket>>,
    queued_bytes: usize,
    closed: bool,
}

fn fnv1a_hash(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

fn build_targeted_filter(
    dl_tcp: &BTreeSet<u16>,
    dl_udp: &BTreeSet<u16>,
    ul_tcp: &BTreeSet<u16>,
    ul_udp: &BTreeSet<u16>,
    global_dl: bool,
    global_ul: bool,
) -> Option<String> {
    if global_dl && global_ul {
        return Some("!loopback and (tcp or udp)".to_string());
    }

    let mut parts = Vec::new();

    if global_dl {
        parts.push("(!loopback and inbound and (tcp or udp))".to_string());
    } else {
        let mut dl_clauses = Vec::new();
        if !dl_tcp.is_empty() {
            let expr = dl_tcp
                .iter()
                .map(|p| format!("tcp.DstPort == {p}"))
                .collect::<Vec<_>>()
                .join(" or ");
            dl_clauses.push(format!("({expr})"));
        }
        if !dl_udp.is_empty() {
            let expr = dl_udp
                .iter()
                .map(|p| format!("udp.DstPort == {p}"))
                .collect::<Vec<_>>()
                .join(" or ");
            dl_clauses.push(format!("({expr})"));
        }
        if !dl_clauses.is_empty() {
            parts.push(format!("(inbound and ({}))", dl_clauses.join(" or ")));
        }
    }

    if global_ul {
        parts.push("(!loopback and outbound and (tcp or udp))".to_string());
    } else {
        let mut ul_clauses = Vec::new();
        if !ul_tcp.is_empty() {
            let expr = ul_tcp
                .iter()
                .map(|p| format!("tcp.SrcPort == {p}"))
                .collect::<Vec<_>>()
                .join(" or ");
            ul_clauses.push(format!("({expr})"));
        }
        if !ul_udp.is_empty() {
            let expr = ul_udp
                .iter()
                .map(|p| format!("udp.SrcPort == {p}"))
                .collect::<Vec<_>>()
                .join(" or ");
            ul_clauses.push(format!("({expr})"));
        }
        if !ul_clauses.is_empty() {
            parts.push(format!("(outbound and ({}))", ul_clauses.join(" or ")));
        }
    }

    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" or "))
    }
}

fn schedule_packet_dual(
    now: Instant,
    pkt_len: usize,
    outbound: bool,
    app_lim: Option<DirectionLimit>,
    global_rate_bps: Option<f64>,
    buckets: &mut HashMap<(BucketKey, bool), BucketState>,
) -> ScheduleDecision {
    let mut app_candidate: Option<(u64, Instant)> = None;
    let mut global_candidate: Option<Instant> = None;

    if let Some(lim) = app_lim {
        let rate = lim.rate_bps.max(1.0);
        let pkt_time_s = (pkt_len as f64) / rate;
        let burst_s = Duration::from_secs_f64(BURST_ALLOWANCE_SECS.max(pkt_time_s));
        let max_delay = Duration::from_secs_f64((4.0 * pkt_time_s).clamp(0.12, 0.30));
        let earliest = now.checked_sub(burst_s).unwrap_or(now);
        let prev = buckets
            .get(&(BucketKey::App(lim.app_key_hash), outbound))
            .map(|b| b.next_available)
            .unwrap_or(earliest);
        let base = if prev < earliest { earliest } else { prev };
        let scheduled_at = base + Duration::from_secs_f64(pkt_time_s);
        if scheduled_at > now + max_delay {
            return ScheduleDecision::Drop;
        }
        app_candidate = Some((lim.app_key_hash, scheduled_at));
    }

    if let Some(g_rate) = global_rate_bps {
        let rate = g_rate.max(1.0);
        let pkt_time_s = (pkt_len as f64) / rate;
        let burst_s = Duration::from_secs_f64(BURST_ALLOWANCE_SECS.max(pkt_time_s));
        let max_delay = Duration::from_secs_f64((4.0 * pkt_time_s).clamp(0.12, 0.30));
        let earliest = now.checked_sub(burst_s).unwrap_or(now);
        let prev = buckets
            .get(&(BucketKey::Global, outbound))
            .map(|b| b.next_available)
            .unwrap_or(earliest);
        let base = if prev < earliest { earliest } else { prev };
        let scheduled_at = base + Duration::from_secs_f64(pkt_time_s);
        if scheduled_at > now + max_delay {
            return ScheduleDecision::Drop;
        }
        global_candidate = Some(scheduled_at);
    }

    let mut target: Option<Instant> = None;
    if let Some((hash, scheduled_at)) = app_candidate {
        buckets.insert(
            (BucketKey::App(hash), outbound),
            BucketState {
                next_available: scheduled_at,
            },
        );
        target = Some(scheduled_at);
    }
    if let Some(scheduled_at) = global_candidate {
        buckets.insert(
            (BucketKey::Global, outbound),
            BucketState {
                next_available: scheduled_at,
            },
        );
        target = Some(match target {
            Some(prev) => prev.max(scheduled_at),
            None => scheduled_at,
        });
    }

    match target {
        Some(t) if t > now + Duration::from_micros(500) => ScheduleDecision::Delay(t),
        _ => ScheduleDecision::Immediate,
    }
}

struct RuntimeHandles {
    running: Arc<AtomicBool>,
    rules_shared: Arc<RwLock<RuleSetSnapshot>>,
    ports_shared: Arc<(Mutex<ActivePortsState>, Condvar)>,
    throttle_map: Arc<RwLock<PortThrottleMap>>,
    flow_handle: Arc<AtomicUsize>,
    net_handle: Arc<AtomicUsize>,
    wfp: Option<WfpBlocker>,
    flow_thread: Option<JoinHandle<()>>,
    net_thread: Option<JoinHandle<()>>,
}

pub struct ShaperEngine {
    pub enabled: bool,
    pub available: bool,
    pub rules: HashMap<String, AppRule>,
    pub global_rule: Option<GlobalRule>,
    pub active_ports_by_app: HashMap<String, usize>,
    runtime: Option<RuntimeHandles>,
}

pub fn is_self_app_id(app_id: &str) -> bool {
    let key = app_id_key(app_id);
    matches!(exe_basename(&key), "nnshaperd.exe" | "nnshaper-win.exe")
}

impl ShaperEngine {
    pub fn new(no_shaper: bool) -> Self {
        if no_shaper {
            return Self {
                enabled: true,
                available: false,
                rules: HashMap::new(),
                global_rule: None,
                active_ports_by_app: HashMap::new(),
                runtime: None,
            };
        }

        let wfp = match WfpBlocker::open() {
            Ok(b) => Some(b),
            Err(e) => {
                eprintln!("nnshaperd wfp unavailable: {e}");
                None
            }
        };

        // Probe WinDivert availability via a lightweight FLOW sniff handle.
        let flow_filter = CString::new("tcp or udp").unwrap();
        let flow_h = unsafe {
            WinDivertOpen(
                flow_filter.as_ptr(),
                WINDIVERT_LAYER_FLOW,
                100,
                WINDIVERT_FLAG_SNIFF | WINDIVERT_FLAG_RECV_ONLY,
            )
        };
        if flow_h == INVALID_WD_HANDLE {
            let err = std::io::Error::last_os_error();
            eprintln!("nnshaperd WinDivert FLOW open failed: {err}");
            let available = wfp.is_some();
            return Self {
                enabled: true,
                available,
                rules: HashMap::new(),
                global_rule: None,
                active_ports_by_app: HashMap::new(),
                runtime: Some(RuntimeHandles {
                    running: Arc::new(AtomicBool::new(false)),
                    rules_shared: Arc::new(RwLock::new(RuleSetSnapshot {
                        enabled: true,
                        rules: HashMap::new(),
                        global_rule: None,
                        version: 0,
                    })),
                    ports_shared: Arc::new((Mutex::new(ActivePortsState::default()), Condvar::new())),
                    throttle_map: Arc::new(RwLock::new(PortThrottleMap::default())),
                    flow_handle: Arc::new(AtomicUsize::new(INVALID_WD_HANDLE as usize)),
                    net_handle: Arc::new(AtomicUsize::new(INVALID_WD_HANDLE as usize)),
                    wfp,
                    flow_thread: None,
                    net_thread: None,
                }),
            };
        }

        let running = Arc::new(AtomicBool::new(true));
        let rules_shared = Arc::new(RwLock::new(RuleSetSnapshot {
            enabled: true,
            rules: HashMap::new(),
            global_rule: None,
            version: 0,
        }));
        let ports_shared = Arc::new((Mutex::new(ActivePortsState::default()), Condvar::new()));
        let throttle_map = Arc::new(RwLock::new(PortThrottleMap::default()));
        let flow_handle = Arc::new(AtomicUsize::new(flow_h as usize));
        let net_handle = Arc::new(AtomicUsize::new(INVALID_WD_HANDLE as usize));

        let flow_thread = spawn_flow_thread(
            flow_h,
            Arc::clone(&running),
            Arc::clone(&rules_shared),
            Arc::clone(&ports_shared),
            Arc::clone(&throttle_map),
            Arc::clone(&net_handle),
        );
        let net_thread = spawn_net_manager_thread(
            Arc::clone(&running),
            Arc::clone(&rules_shared),
            Arc::clone(&ports_shared),
            Arc::clone(&throttle_map),
            Arc::clone(&net_handle),
        );

        Self {
            enabled: true,
            available: true,
            rules: HashMap::new(),
            global_rule: None,
            active_ports_by_app: HashMap::new(),
            runtime: Some(RuntimeHandles {
                running,
                rules_shared,
                ports_shared,
                throttle_map,
                flow_handle,
                net_handle,
                wfp,
                flow_thread: Some(flow_thread),
                net_thread: Some(net_thread),
            }),
        }
    }

    pub fn set_rule(&mut self, mut rule: AppRule) {
        let norm = normalize_app_id(&rule.app_id);
        if norm.is_empty() {
            return;
        }
        rule.app_id = norm;
        if rule.blocked && is_self_app_id(&rule.app_id) {
            rule.blocked = false;
        }
        rule.download_limit_bps = rule
            .download_limit_bps
            .map(|v| v.clamp(MIN_LIMIT_BPS, MAX_LIMIT_BPS));
        rule.upload_limit_bps = rule
            .upload_limit_bps
            .map(|v| v.clamp(MIN_LIMIT_BPS, MAX_LIMIT_BPS));

        let key = app_id_key(&rule.app_id);
        // Remove any prior entry with matching lowercase key.
        self.rules.retain(|k, _| app_id_key(k) != key);
        if rule.blocked || rule.download_limit_bps.is_some() || rule.upload_limit_bps.is_some() {
            self.rules.insert(rule.app_id.clone(), rule);
        }
        self.apply_rules_to_runtime();
    }

    pub fn set_global_rule(
        &mut self,
        download_limit_bps: Option<u64>,
        upload_limit_bps: Option<u64>,
    ) {
        let dl = download_limit_bps.map(|v| v.clamp(MIN_LIMIT_BPS, MAX_LIMIT_BPS));
        let ul = upload_limit_bps.map(|v| v.clamp(MIN_LIMIT_BPS, MAX_LIMIT_BPS));
        if dl.is_none() && ul.is_none() {
            self.global_rule = None;
        } else {
            self.global_rule = Some(GlobalRule {
                download_limit_bps: dl,
                upload_limit_bps: ul,
            });
        }
        self.apply_rules_to_runtime();
    }

    pub fn export_state(&self) -> PersistedState {
        let mut rules: Vec<AppRule> = self.rules.values().cloned().collect();
        rules.sort_by(|a, b| a.app_id.cmp(&b.app_id));
        PersistedState {
            version: STATE_SCHEMA_VERSION,
            enabled: self.enabled,
            rules,
            global_rule: self.global_rule.clone(),
        }
    }

    pub fn apply_persisted_state(&mut self, state: PersistedState) {
        self.enabled = state.enabled;
        self.rules.clear();
        for mut rule in state.rules {
            let norm = normalize_app_id(&rule.app_id);
            if norm.is_empty() {
                continue;
            }
            rule.app_id = norm;
            if rule.blocked && is_self_app_id(&rule.app_id) {
                rule.blocked = false;
            }
            rule.download_limit_bps = rule
                .download_limit_bps
                .map(|v| v.clamp(MIN_LIMIT_BPS, MAX_LIMIT_BPS));
            rule.upload_limit_bps = rule
                .upload_limit_bps
                .map(|v| v.clamp(MIN_LIMIT_BPS, MAX_LIMIT_BPS));
            if rule.blocked || rule.download_limit_bps.is_some() || rule.upload_limit_bps.is_some()
            {
                self.rules.insert(rule.app_id.clone(), rule);
            }
        }
        if let Some(g) = state.global_rule {
            let dl = g
                .download_limit_bps
                .map(|v| v.clamp(MIN_LIMIT_BPS, MAX_LIMIT_BPS));
            let ul = g
                .upload_limit_bps
                .map(|v| v.clamp(MIN_LIMIT_BPS, MAX_LIMIT_BPS));
            self.global_rule = if dl.is_none() && ul.is_none() {
                None
            } else {
                Some(GlobalRule {
                    download_limit_bps: dl,
                    upload_limit_bps: ul,
                })
            };
        } else {
            self.global_rule = None;
        }
        self.apply_rules_to_runtime();
    }

    pub fn reset_all(&mut self) {
        self.rules.clear();
        self.global_rule = None;
        self.apply_rules_to_runtime();
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
        self.apply_rules_to_runtime();
    }

    pub fn refresh_port_counts(&mut self) {
        if let Some(rt) = &self.runtime {
            if let Ok(st) = rt.ports_shared.0.lock() {
                self.active_ports_by_app.clear();
                for (app_id, _) in &self.rules {
                    let key = app_id_key(app_id);
                    if let Some(&cnt) = st.counts.get(&key) {
                        self.active_ports_by_app.insert(app_id.clone(), cnt);
                    }
                }
            }
        }
    }

    fn apply_rules_to_runtime(&mut self) {
        let Some(rt) = self.runtime.as_mut() else {
            return;
        };

        let blocked_paths: Vec<String> = if self.enabled {
            self.rules
                .values()
                .filter(|r| r.blocked)
                .map(|r| r.app_id.clone())
                .collect()
        } else {
            Vec::new()
        };
        if let Some(wfp) = rt.wfp.as_mut() {
            wfp.sync_blocked_apps(&blocked_paths);
        }

        let mut rules_by_key: HashMap<String, AppRule> = HashMap::new();
        let active_global = if self.enabled {
            self.global_rule.clone()
        } else {
            None
        };
        if self.enabled {
            for r in self.rules.values() {
                if r.download_limit_bps.is_some() || r.upload_limit_bps.is_some() {
                    rules_by_key.insert(app_id_key(&r.app_id), r.clone());
                }
            }
        }

        // Update shared rules snapshot.
        let mut need_filter_rebuild = false;
        if let Ok(mut rs) = rt.rules_shared.write() {
            let old_global_dl = rs
                .global_rule
                .as_ref()
                .and_then(|g| g.download_limit_bps)
                .is_some();
            let old_global_ul = rs
                .global_rule
                .as_ref()
                .and_then(|g| g.upload_limit_bps)
                .is_some();
            let new_global_dl = active_global
                .as_ref()
                .and_then(|g| g.download_limit_bps)
                .is_some();
            let new_global_ul = active_global
                .as_ref()
                .and_then(|g| g.upload_limit_bps)
                .is_some();

            let old_keys: HashSet<&String> = rs.rules.keys().collect();
            let new_keys: HashSet<&String> = rules_by_key.keys().collect();
            if rs.enabled != self.enabled
                || old_global_dl != new_global_dl
                || old_global_ul != new_global_ul
                || old_keys != new_keys
            {
                need_filter_rebuild = true;
            } else {
                // Check if direction presence (DL vs UL) changed for any key.
                for (k, new_r) in &rules_by_key {
                    if let Some(old_r) = rs.rules.get(k) {
                        if old_r.download_limit_bps.is_some() != new_r.download_limit_bps.is_some()
                            || old_r.upload_limit_bps.is_some() != new_r.upload_limit_bps.is_some()
                        {
                            need_filter_rebuild = true;
                            break;
                        }
                    }
                }
            }
            rs.enabled = self.enabled;
            rs.rules = rules_by_key.clone();
            rs.global_rule = active_global.clone();
            rs.version += 1;
        }

        // Seed existing TCP/UDP sockets for any currently limited app (covers pre-existing connections).
        let seeded_ports = if !rules_by_key.is_empty() && need_filter_rebuild {
            collect_existing_ports_for_apps(&rules_by_key)
        } else {
            HashMap::new()
        };

        // Rebuild in-place throttle map (speed changes apply immediately without reopening WinDivert).
        if let Ok(mut ps) = rt.ports_shared.0.lock() {
            for (k, (tcp, udp)) in seeded_ports {
                let entry = ps.by_app.entry(k).or_default();
                entry.0.extend(tcp);
                entry.1.extend(udp);
            }
            // Drop stale keys that are no longer ruled.
            ps.by_app.retain(|k, _| rules_by_key.contains_key(k));
            let new_counts: Vec<(String, usize)> = ps
                .by_app
                .iter()
                .map(|(k, (tcp, udp))| (k.clone(), tcp.len() + udp.len()))
                .collect();
            ps.counts.clear();
            for (k, cnt) in new_counts {
                ps.counts.insert(k, cnt);
            }

            if let Ok(mut tm) = rt.throttle_map.write() {
                rebuild_throttle_map(&mut tm, &rules_by_key, active_global.as_ref(), &ps.by_app);
            }

            if need_filter_rebuild {
                ps.filter_version += 1;
                let nh = rt.net_handle.load(Ordering::Acquire) as isize;
                if nh != INVALID_WD_HANDLE {
                    unsafe { WinDivertShutdown(nh, WINDIVERT_SHUTDOWN_BOTH) };
                }
                rt.ports_shared.1.notify_all();
            }
        }
    }

    pub fn shutdown(&mut self) {
        if let Some(mut rt) = self.runtime.take() {
            rt.running.store(false, Ordering::Release);
            let fh = rt.flow_handle.swap(INVALID_WD_HANDLE as usize, Ordering::AcqRel) as isize;
            if fh != INVALID_WD_HANDLE {
                unsafe { WinDivertShutdown(fh, WINDIVERT_SHUTDOWN_BOTH) };
            }
            let nh = rt.net_handle.load(Ordering::Acquire) as isize;
            if nh != INVALID_WD_HANDLE {
                unsafe { WinDivertShutdown(nh, WINDIVERT_SHUTDOWN_BOTH) };
            }
            rt.ports_shared.1.notify_all();

            if let Some(t) = rt.flow_thread.take() {
                let _ = t.join();
            }
            if let Some(t) = rt.net_thread.take() {
                let _ = t.join();
            }
            if let Some(mut wfp) = rt.wfp.take() {
                wfp.close();
            }
        }
    }
}

impl Drop for ShaperEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

fn collect_existing_ports_for_apps(
    rules_by_key: &HashMap<String, AppRule>,
) -> HashMap<String, (BTreeSet<u16>, BTreeSet<u16>)> {
    let mut result: HashMap<String, (BTreeSet<u16>, BTreeSet<u16>)> = HashMap::new();
    let by_pid = snapshot_existing_ports_by_pid();
    for (pid, (tcp_list, udp_list)) in by_pid {
        if let Some(path) = query_process_image(pid) {
            let key = app_id_key(&path);
            if rules_by_key.contains_key(&key) {
                let entry = result.entry(key).or_default();
                entry.0.extend(tcp_list);
                entry.1.extend(udp_list);
            }
        }
    }
    result
}

fn rebuild_throttle_map(
    tm: &mut PortThrottleMap,
    rules_by_key: &HashMap<String, AppRule>,
    global_rule: Option<&GlobalRule>,
    by_app: &HashMap<String, (BTreeSet<u16>, BTreeSet<u16>)>,
) {
    tm.dl.clear();
    tm.ul.clear();
    tm.global_dl_bps = global_rule
        .and_then(|g| g.download_limit_bps)
        .map(|v| v as f64);
    tm.global_ul_bps = global_rule
        .and_then(|g| g.upload_limit_bps)
        .map(|v| v as f64);
    for (key, rule) in rules_by_key {
        let Some((tcp, udp)) = by_app.get(key) else {
            continue;
        };
        let hash = fnv1a_hash(key);
        if let Some(dl_bps) = rule.download_limit_bps {
            let lim = DirectionLimit {
                app_key_hash: hash,
                rate_bps: dl_bps as f64,
            };
            for &p in tcp {
                tm.dl.insert((6, p), lim);
            }
            for &p in udp {
                tm.dl.insert((17, p), lim);
            }
        }
        if let Some(ul_bps) = rule.upload_limit_bps {
            let lim = DirectionLimit {
                app_key_hash: hash,
                rate_bps: ul_bps as f64,
            };
            for &p in tcp {
                tm.ul.insert((6, p), lim);
            }
            for &p in udp {
                tm.ul.insert((17, p), lim);
            }
        }
    }
}

fn spawn_flow_thread(
    flow_h: isize,
    running: Arc<AtomicBool>,
    rules_shared: Arc<RwLock<RuleSetSnapshot>>,
    ports_shared: Arc<(Mutex<ActivePortsState>, Condvar)>,
    throttle_map: Arc<RwLock<PortThrottleMap>>,
    net_handle: Arc<AtomicUsize>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        // endpoint_id -> (app_key, proto, local_port)
        let mut active_flows: HashMap<u64, (String, u8, u16)> = HashMap::new();
        let mut pid_key_cache: HashMap<u32, String> = HashMap::new();
        let mut addr = WinDivertAddress::default();

        while running.load(Ordering::Relaxed) {
            let ok = unsafe { WinDivertRecv(flow_h, null_mut(), 0, null_mut(), &mut addr) };
            if ok == 0 {
                if !running.load(Ordering::Relaxed) {
                    break;
                }
                let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
                if err == 995 || err == 232 || err == 6 {
                    break;
                }
                continue;
            }

            let ev = addr.event();
            let flow = addr.flow();
            if ev == WINDIVERT_EVENT_FLOW_ESTABLISHED {
                if flow.local_port == 0 || (flow.protocol != 6 && flow.protocol != 17) {
                    continue;
                }
                let key = if let Some(cached) = pid_key_cache.get(&flow.process_id) {
                    cached.clone()
                } else {
                    let resolved = query_process_image(flow.process_id)
                        .map(|p| app_id_key(&p))
                        .unwrap_or_default();
                    if pid_key_cache.len() > 4096 {
                        pid_key_cache.clear();
                    }
                    pid_key_cache.insert(flow.process_id, resolved.clone());
                    resolved
                };
                if key.is_empty() {
                    continue;
                }

                let is_limited = rules_shared
                    .read()
                    .map(|rs| rs.enabled && rs.rules.contains_key(&key))
                    .unwrap_or(false);
                if is_limited {
                    active_flows.insert(flow.endpoint_id, (key.clone(), flow.protocol, flow.local_port));
                    let (mtx, cv) = &*ports_shared;
                    if let Ok(mut ps) = mtx.lock() {
                        let (changed, count) = {
                            let entry = ps.by_app.entry(key.clone()).or_default();
                            let ch = if flow.protocol == 6 {
                                entry.0.insert(flow.local_port)
                            } else {
                                entry.1.insert(flow.local_port)
                            };
                            (ch, entry.0.len() + entry.1.len())
                        };
                        if changed {
                            ps.counts.insert(key.clone(), count);
                            let mut rebuild_net = true;
                            if let (Ok(rs), Ok(mut tm)) = (rules_shared.read(), throttle_map.write())
                            {
                                rebuild_throttle_map(
                                    &mut tm,
                                    &rs.rules,
                                    rs.global_rule.as_ref(),
                                    &ps.by_app,
                                );
                                let global_has_dl = rs
                                    .global_rule
                                    .as_ref()
                                    .and_then(|g| g.download_limit_bps)
                                    .is_some();
                                let global_has_ul = rs
                                    .global_rule
                                    .as_ref()
                                    .and_then(|g| g.upload_limit_bps)
                                    .is_some();
                                if let Some(rule) = rs.rules.get(&key) {
                                    let dl_uncovered =
                                        rule.download_limit_bps.is_some() && !global_has_dl;
                                    let ul_uncovered =
                                        rule.upload_limit_bps.is_some() && !global_has_ul;
                                    rebuild_net = dl_uncovered || ul_uncovered;
                                }
                            }
                            if rebuild_net {
                                ps.filter_version += 1;
                                let nh = net_handle.load(Ordering::Acquire) as isize;
                                if nh != INVALID_WD_HANDLE {
                                    unsafe { WinDivertShutdown(nh, WINDIVERT_SHUTDOWN_BOTH) };
                                }
                                cv.notify_all();
                            }
                        }
                    }
                }
            } else if ev == WINDIVERT_EVENT_FLOW_DELETED {
                pid_key_cache.remove(&flow.process_id);
                if let Some((key, proto, lport)) = active_flows.remove(&flow.endpoint_id) {
                    let still_used = active_flows
                        .values()
                        .any(|(k, p, lp)| k == &key && *p == proto && *lp == lport);
                    if !still_used {
                        let (mtx, cv) = &*ports_shared;
                        if let Ok(mut ps) = mtx.lock() {
                            let mut changed = false;
                            if let Some(entry) = ps.by_app.get_mut(&key) {
                                changed = if proto == 6 {
                                    entry.0.remove(&lport)
                                } else {
                                    entry.1.remove(&lport)
                                };
                                if changed {
                                    let len = entry.0.len() + entry.1.len();
                                    if len == 0 {
                                        ps.by_app.remove(&key);
                                        ps.counts.remove(&key);
                                    } else {
                                        ps.counts.insert(key.clone(), len);
                                    }
                                }
                            }
                            if changed {
                                let mut rebuild_net = true;
                                if let (Ok(rs), Ok(mut tm)) =
                                    (rules_shared.read(), throttle_map.write())
                                {
                                    rebuild_throttle_map(
                                        &mut tm,
                                        &rs.rules,
                                        rs.global_rule.as_ref(),
                                        &ps.by_app,
                                    );
                                    let global_has_dl = rs
                                        .global_rule
                                        .as_ref()
                                        .and_then(|g| g.download_limit_bps)
                                        .is_some();
                                    let global_has_ul = rs
                                        .global_rule
                                        .as_ref()
                                        .and_then(|g| g.upload_limit_bps)
                                        .is_some();
                                    if let Some(rule) = rs.rules.get(&key) {
                                        let dl_uncovered =
                                            rule.download_limit_bps.is_some() && !global_has_dl;
                                        let ul_uncovered =
                                            rule.upload_limit_bps.is_some() && !global_has_ul;
                                        rebuild_net = dl_uncovered || ul_uncovered;
                                    }
                                }
                                if rebuild_net {
                                    ps.filter_version += 1;
                                    let nh = net_handle.load(Ordering::Acquire) as isize;
                                    if nh != INVALID_WD_HANDLE {
                                        unsafe { WinDivertShutdown(nh, WINDIVERT_SHUTDOWN_BOTH) };
                                    }
                                    cv.notify_all();
                                }
                            }
                        }
                    }
                }
            }
        }
        unsafe { WinDivertClose(flow_h) };
    })
}

fn spawn_net_manager_thread(
    running: Arc<AtomicBool>,
    rules_shared: Arc<RwLock<RuleSetSnapshot>>,
    ports_shared: Arc<(Mutex<ActivePortsState>, Condvar)>,
    throttle_map: Arc<RwLock<PortThrottleMap>>,
    net_handle_slot: Arc<AtomicUsize>,
) -> JoinHandle<()> {
    std::thread::spawn(move || {
        while running.load(Ordering::Relaxed) {
            let (filter_opt, cur_ver) = {
                let (mtx, cv) = &*ports_shared;
                let mut ps = mtx.lock().unwrap();
                loop {
                    if !running.load(Ordering::Relaxed) {
                        return;
                    }
                    let filter = if let Ok(rs) = rules_shared.read() {
                        if !rs.enabled {
                            None
                        } else {
                            let mut dl_tcp = BTreeSet::new();
                            let mut dl_udp = BTreeSet::new();
                            let mut ul_tcp = BTreeSet::new();
                            let mut ul_udp = BTreeSet::new();
                            for (key, rule) in &rs.rules {
                                if let Some((tcp, udp)) = ps.by_app.get(key) {
                                    if rule.download_limit_bps.is_some() {
                                        dl_tcp.extend(tcp.iter().copied());
                                        dl_udp.extend(udp.iter().copied());
                                    }
                                    if rule.upload_limit_bps.is_some() {
                                        ul_tcp.extend(tcp.iter().copied());
                                        ul_udp.extend(udp.iter().copied());
                                    }
                                }
                            }
                            let global_dl = rs
                                .global_rule
                                .as_ref()
                                .and_then(|g| g.download_limit_bps)
                                .is_some();
                            let global_ul = rs
                                .global_rule
                                .as_ref()
                                .and_then(|g| g.upload_limit_bps)
                                .is_some();
                            build_targeted_filter(
                                &dl_tcp, &dl_udp, &ul_tcp, &ul_udp, global_dl, global_ul,
                            )
                        }
                    } else {
                        None
                    };

                    if filter.is_some() {
                        break (filter, ps.filter_version);
                    }
                    let (new_ps, _) = cv.wait_timeout(ps, Duration::from_millis(250)).unwrap();
                    ps = new_ps;
                }
            };

            let Some(filter_str) = filter_opt else {
                continue;
            };
            let Ok(filter_c) = CString::new(filter_str.as_str()) else {
                continue;
            };

            let h = unsafe { WinDivertOpen(filter_c.as_ptr(), WINDIVERT_LAYER_NETWORK, 0, 0) };
            if h == INVALID_WD_HANDLE {
                eprintln!(
                    "nnshaperd WinDivertOpen(NETWORK) failed: {}",
                    std::io::Error::last_os_error()
                );
                std::thread::sleep(Duration::from_millis(150));
                continue;
            }
            unsafe {
                WinDivertSetParam(h, WINDIVERT_PARAM_QUEUE_LENGTH, 2048);
                WinDivertSetParam(h, WINDIVERT_PARAM_QUEUE_TIME, 500);
                WinDivertSetParam(h, WINDIVERT_PARAM_QUEUE_SIZE, 2 * 1024 * 1024);
                timeBeginPeriod(1);
            }
            net_handle_slot.store(h as usize, Ordering::Release);

            // Check if filter changed while opening.
            let stale = ports_shared
                .0
                .lock()
                .map(|ps| ps.filter_version != cur_ver)
                .unwrap_or(true);
            if stale || !running.load(Ordering::Relaxed) {
                net_handle_slot.store(INVALID_WD_HANDLE as usize, Ordering::Release);
                unsafe {
                    WinDivertClose(h);
                    timeEndPeriod(1);
                }
                continue;
            }

            let pacer_state = Arc::new((
                Mutex::new(PacerQueue {
                    heap: BinaryHeap::new(),
                    queued_bytes: 0,
                    closed: false,
                }),
                Condvar::new(),
            ));

            // Pacer thread: wakes at earliest release_at and sends packet.
            let pacer_q = Arc::clone(&pacer_state);
            let pacer_thread = std::thread::spawn(move || {
                let mut sent = 0u32;
                loop {
                    let pkt_opt = {
                        let (mtx, cv) = &*pacer_q;
                        let mut q = mtx.lock().unwrap();
                        loop {
                            if let Some(Reverse(top)) = q.heap.peek() {
                                let now = Instant::now();
                                if top.release_at <= now || q.closed {
                                    let Reverse(pkt) = q.heap.pop().unwrap();
                                    q.queued_bytes = q.queued_bytes.saturating_sub(pkt.data.len());
                                    break Some(pkt);
                                }
                                let wait = top.release_at.saturating_duration_since(now);
                                let (new_q, _) = cv.wait_timeout(q, wait).unwrap();
                                q = new_q;
                            } else if q.closed {
                                break None;
                            } else {
                                q = cv.wait(q).unwrap();
                            }
                        }
                    };
                    let Some(pkt) = pkt_opt else { break };
                    unsafe {
                        WinDivertSend(
                            h,
                            pkt.data.as_ptr() as *const c_void,
                            pkt.data.len() as u32,
                            &mut sent,
                            &pkt.addr,
                        );
                    }
                }
            });

            // Recv loop (never sleeps): computes virtual finish time per app + global bucket.
            let mut pkt_buf = vec![0u8; 65_536];
            let mut addr = WinDivertAddress::default();
            let mut buckets: HashMap<(BucketKey, bool), BucketState> = HashMap::new();
            let mut seq = 0u64;
            let mut recv_len = 0u32;
            let mut sent_imm = 0u32;

            while running.load(Ordering::Relaxed) {
                if ports_shared
                    .0
                    .lock()
                    .map(|ps| ps.filter_version != cur_ver)
                    .unwrap_or(true)
                {
                    break;
                }

                let ok = unsafe {
                    WinDivertRecv(
                        h,
                        pkt_buf.as_mut_ptr() as *mut c_void,
                        pkt_buf.len() as u32,
                        &mut recv_len,
                        &mut addr,
                    )
                };
                if ok == 0 {
                    break;
                }
                let pkt = &pkt_buf[..recv_len as usize];
                let outbound = addr.outbound();
                let ipv6 = addr.ipv6();

                let decision = if let Some((proto, local_port, is_ctrl)) =
                    parse_packet_local_port(pkt, outbound, ipv6)
                {
                    if is_ctrl {
                        ScheduleDecision::Immediate
                    } else {
                        let (app_lim, global_rate) = throttle_map
                            .read()
                            .ok()
                            .map(|tm| {
                                if outbound {
                                    (tm.ul.get(&(proto, local_port)).copied(), tm.global_ul_bps)
                                } else {
                                    (tm.dl.get(&(proto, local_port)).copied(), tm.global_dl_bps)
                                }
                            })
                            .unwrap_or((None, None));
                        if app_lim.is_none() && global_rate.is_none() {
                            ScheduleDecision::Immediate
                        } else {
                            schedule_packet_dual(
                                Instant::now(),
                                recv_len as usize,
                                outbound,
                                app_lim,
                                global_rate,
                                &mut buckets,
                            )
                        }
                    }
                } else {
                    ScheduleDecision::Immediate
                };

                match decision {
                    ScheduleDecision::Drop => continue,
                    ScheduleDecision::Delay(release_at) => {
                        let (mtx, cv) = &*pacer_state;
                        if let Ok(mut q) = mtx.lock() {
                            if q.heap.len() < MAX_PACER_QUEUE_PACKETS
                                && q.queued_bytes + pkt.len() <= MAX_PACER_QUEUE_BYTES
                            {
                                seq = seq.wrapping_add(1);
                                q.queued_bytes += pkt.len();
                                q.heap.push(Reverse(ScheduledPacket {
                                    release_at,
                                    seq,
                                    data: pkt.to_vec(),
                                    addr,
                                }));
                                cv.notify_one();
                            }
                        }
                    }
                    ScheduleDecision::Immediate => unsafe {
                        WinDivertSend(
                            h,
                            pkt.as_ptr() as *const c_void,
                            recv_len,
                            &mut sent_imm,
                            &addr,
                        );
                    },
                }
            }

            // Close queue, join pacer BEFORE closing WinDivert handle (zero use-after-close).
            {
                let (mtx, cv) = &*pacer_state;
                if let Ok(mut q) = mtx.lock() {
                    q.closed = true;
                }
                cv.notify_all();
            }
            let _ = pacer_thread.join();

            net_handle_slot.store(INVALID_WD_HANDLE as usize, Ordering::Release);
            unsafe {
                WinDivertClose(h);
                timeEndPeriod(1);
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_targeted_filter_handles_global_combinations() {
        let mut dl_tcp = BTreeSet::new();
        dl_tcp.insert(50000);
        let mut ul_udp = BTreeSet::new();
        ul_udp.insert(53);
        let empty = BTreeSet::new();

        assert_eq!(
            build_targeted_filter(&dl_tcp, &empty, &empty, &ul_udp, true, true),
            Some("!loopback and (tcp or udp)".to_string())
        );
        assert_eq!(
            build_targeted_filter(&empty, &empty, &empty, &empty, true, false),
            Some("(!loopback and inbound and (tcp or udp))".to_string())
        );
        assert_eq!(
            build_targeted_filter(&empty, &empty, &empty, &empty, false, true),
            Some("(!loopback and outbound and (tcp or udp))".to_string())
        );
        assert_eq!(
            build_targeted_filter(&dl_tcp, &empty, &empty, &ul_udp, true, false),
            Some(
                "(!loopback and inbound and (tcp or udp)) or (outbound and ((udp.SrcPort == 53)))"
                    .to_string()
            )
        );
        assert_eq!(
            build_targeted_filter(&dl_tcp, &empty, &empty, &ul_udp, false, false),
            Some(
                "(inbound and ((tcp.DstPort == 50000))) or (outbound and ((udp.SrcPort == 53)))"
                    .to_string()
            )
        );
        assert_eq!(
            build_targeted_filter(&empty, &empty, &empty, &empty, false, false),
            None
        );
    }

    #[test]
    fn schedule_packet_dual_enforces_both_and_drops_atomically() {
        let now = Instant::now();
        let mut buckets: HashMap<(BucketKey, bool), BucketState> = HashMap::new();
        let app_lim = Some(DirectionLimit {
            app_key_hash: 42,
            rate_bps: 100_000.0,
        });

        // Pre-fill global bucket close to drop ceiling so the next packet drops on global.
        buckets.insert(
            (BucketKey::Global, false),
            BucketState {
                next_available: now + Duration::from_millis(290),
            },
        );
        let initial_app = now + Duration::from_millis(10);
        buckets.insert(
            (BucketKey::App(42), false),
            BucketState {
                next_available: initial_app,
            },
        );

        let dec = schedule_packet_dual(now, 1500, false, app_lim, Some(100_000.0), &mut buckets);
        assert_eq!(dec, ScheduleDecision::Drop);
        // App bucket must NOT have been charged on atomic drop.
        assert_eq!(
            buckets[&(BucketKey::App(42), false)].next_available,
            initial_app
        );

        // Now reset buckets and ensure dual scheduling picks max(app_t, global_t).
        buckets.clear();
        buckets.insert(
            (BucketKey::App(42), false),
            BucketState {
                next_available: now + Duration::from_millis(20),
            },
        );
        buckets.insert(
            (BucketKey::Global, false),
            BucketState {
                next_available: now + Duration::from_millis(60),
            },
        );
        match schedule_packet_dual(now, 1000, false, app_lim, Some(100_000.0), &mut buckets) {
            ScheduleDecision::Delay(t) => {
                assert_eq!(t, buckets[&(BucketKey::Global, false)].next_available);
                assert!(t > buckets[&(BucketKey::App(42), false)].next_available);
            }
            other => panic!("expected Delay, got {other:?}"),
        }

        // Global-only enforcement when app_lim is None.
        buckets.clear();
        buckets.insert(
            (BucketKey::Global, true),
            BucketState {
                next_available: now + Duration::from_millis(10),
            },
        );
        match schedule_packet_dual(now, 1000, true, None, Some(50_000.0), &mut buckets) {
            ScheduleDecision::Delay(t) => {
                assert_eq!(t, now + Duration::from_millis(30));
            }
            other => panic!("expected Delay for global-only, got {other:?}"),
        }
    }

    #[test]
    fn prevents_blocking_self_app_id() {
        assert!(is_self_app_id(r"C:\ProgramData\nnShaper\bin\nnshaperd.exe"));
        assert!(is_self_app_id(r"\\?\c:/Program Files/nnShaper/nnshaper-win.exe"));
        assert!(!is_self_app_id(r"C:\Windows\System32\svchost.exe"));

        let mut eng = ShaperEngine::new(true);
        eng.set_rule(AppRule {
            app_id: r"C:\ProgramData\nnShaper\bin\nnshaperd.exe".into(),
            download_limit_bps: None,
            upload_limit_bps: None,
            blocked: true,
        });
        assert!(eng.rules.is_empty());

        eng.apply_persisted_state(PersistedState {
            version: STATE_SCHEMA_VERSION,
            enabled: true,
            rules: vec![AppRule {
                app_id: r"C:\Program Files\nnShaper\nnshaper-win.exe".into(),
                download_limit_bps: Some(2_000_000),
                upload_limit_bps: None,
                blocked: true,
            }],
            global_rule: None,
        });
        let stored = eng
            .rules
            .get(r"C:\Program Files\nnShaper\nnshaper-win.exe")
            .expect("limit preserved");
        assert!(!stored.blocked);
        assert_eq!(stored.download_limit_bps, Some(2_000_000));
    }
}
