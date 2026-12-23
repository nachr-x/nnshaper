use std::collections::{BTreeSet, HashMap, HashSet, VecDeque};
use std::io::Read;
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::ffi::{self, NtstatFlowDesc, NtstatHandler, NtstatStream};
use crate::process::{self, AppIdentity};
use crate::protocol::{AppTrafficEntry, DaemonSnapshot, SpeedPoint};
use crate::shaper::{AppSyncInput, ShaperEngine};
use crate::stats::StatsStore;

const HISTORY_LEN: usize = 60;
const STALE_APP_TTL: Duration = Duration::from_secs(15);
const MAX_SNAPSHOT_APPS: usize = 50;
const MAX_TRACKED_APPS: usize = 200;
const MAX_PID_CACHE_ENTRIES: usize = 4096;

/// If a blocked app opens more than 30 new ports within 1s (tight reconnect loop after RST),
/// automatically switch its PF rules to silent `block drop` for 10s so kernel TCP SYN backoff
/// puts the rogue retry loop to sleep at 0% CPU.
const STORM_WINDOW: Duration = Duration::from_secs(1);
const STORM_NEW_PORT_THRESHOLD: u32 = 30;
const STORM_BLACKHOLE_DURATION: Duration = Duration::from_secs(10);
const UNBOUND_PROBE_WINDOW: Duration = Duration::from_millis(500);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShaperSignal {
    /// Real-time socket lifecycle notification from `ntstat` for a watched app.
    FlowChanged,
}

fn now_unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

#[derive(Debug)]
struct AppCounters {
    identity: AppIdentity,
    rx_bps: u64,
    tx_bps: u64,
    session_rx_bytes: u64,
    session_tx_bytes: u64,
    pids: Vec<i32>,
    last_seen: Instant,
    last_active_unix_ms: u64,
}

#[derive(Debug, Clone)]
struct TrackedFlow {
    identity: AppIdentity,
    pid_identity: Option<AppIdentity>,
    epid_identity: Option<AppIdentity>,
    pid: i32,
    epid: i32,
    proto: u8,
    local_port: u16,
    is_inactive: bool,
    is_preexisting: bool,
    created_at: Instant,
    last_rx: Option<u64>,
    last_tx: Option<u64>,
}

#[derive(Debug, Clone)]
struct RetryStormTracker {
    window_start: Instant,
    new_ports_in_window: u32,
    drop_mode_until: Option<Instant>,
}

fn choose_effective_identity(
    pid_ident: &Option<AppIdentity>,
    epid_ident: &Option<AppIdentity>,
    watched_rules: &HashSet<String>,
) -> Option<AppIdentity> {
    if let Some(eid) = epid_ident {
        if watched_rules.contains(&eid.app_id) {
            return Some(eid.clone());
        }
    }
    if let Some(pid_id) = pid_ident {
        if watched_rules.contains(&pid_id.app_id) {
            return Some(pid_id.clone());
        }
    }
    if let Some(eid) = epid_ident {
        if eid.bundle_path.is_some() {
            let prefer_epid = match pid_ident {
                None => true,
                Some(pid_id) => {
                    pid_id.bundle_path.is_none() || pid_id.app_id.starts_with("/System/Library/")
                }
            };
            if prefer_epid {
                return Some(eid.clone());
            }
        }
    }
    pid_ident.clone().or_else(|| epid_ident.clone())
}

#[derive(Debug)]
pub struct MonitorState {
    pub primary_interface: String,
    pub global_rx_bps: u64,
    pub global_tx_bps: u64,
    pub session_rx_bytes: u64,
    pub session_tx_bytes: u64,
    pub history: VecDeque<SpeedPoint>,
    apps: HashMap<String, AppCounters>,
    running_pids_by_app: HashMap<String, (AppIdentity, Vec<i32>)>,
    watched_rule_apps: HashSet<String>,
    ntstat_ready: bool,
    flows: HashMap<u64, TrackedFlow>,
    pid_flow_refcounts: HashMap<i32, usize>,
    pending_ntstat_deltas: HashMap<String, (AppIdentity, u64, u64, Vec<i32>)>,
    storm_trackers: HashMap<String, RetryStormTracker>,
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
        let primary_interface = ffi::global_if_bytes()
            .map(|(_, _, iface)| iface)
            .unwrap_or_else(|| "--".to_string());
        Self {
            primary_interface,
            global_rx_bps: 0,
            global_tx_bps: 0,
            session_rx_bytes: 0,
            session_tx_bytes: 0,
            history,
            apps: HashMap::new(),
            running_pids_by_app: HashMap::new(),
            watched_rule_apps: HashSet::new(),
            ntstat_ready: false,
            flows: HashMap::new(),
            pid_flow_refcounts: HashMap::new(),
            pending_ntstat_deltas: HashMap::new(),
            storm_trackers: HashMap::new(),
            stats,
        }
    }

    pub fn set_watched_rules(&mut self, rule_apps: HashSet<String>) {
        self.watched_rule_apps = rule_apps;
        self.storm_trackers
            .retain(|app_id, _| self.watched_rule_apps.contains(app_id));
        for flow in self.flows.values_mut() {
            if let Some(updated) = choose_effective_identity(
                &flow.pid_identity,
                &flow.epid_identity,
                &self.watched_rule_apps,
            ) {
                flow.identity = updated;
            }
        }
    }

    pub fn mark_ntstat_ready(&mut self) {
        self.ntstat_ready = true;
        self.prune_stale_running_pids();
    }

    fn prune_stale_running_pids(&mut self) {
        let watched = &self.watched_rule_apps;
        self.running_pids_by_app.retain(|app_id, (_, pids)| {
            if !watched.contains(app_id) {
                return false;
            }
            pids.retain(|&pid| process::pid_belongs_to_app(pid, app_id));
            !pids.is_empty()
        });
    }

    pub fn has_recent_unbound_ruled_flows(&self) -> bool {
        if self.watched_rule_apps.is_empty() {
            return false;
        }
        let now = Instant::now();
        self.flows.values().any(|f| {
            !f.is_inactive
                && f.local_port == 0
                && self.watched_rule_apps.contains(&f.identity.app_id)
                && now.duration_since(f.created_at) < UNBOUND_PROBE_WINDOW
        })
    }

    fn inc_pid_ref(&mut self, pid: i32) {
        if pid > 0 {
            let count = self.pid_flow_refcounts.entry(pid).or_insert(0);
            *count += 1;
        }
    }

    fn dec_pid_ref(&mut self, pid: i32, evicted_out: &mut Vec<i32>) {
        if pid <= 0 {
            return;
        }
        if let Some(count) = self.pid_flow_refcounts.get_mut(&pid) {
            if *count <= 1 {
                self.pid_flow_refcounts.remove(&pid);
                evicted_out.push(pid);
            } else {
                *count -= 1;
            }
        }
    }

    fn record_ruled_port_open(&mut self, app_id: &str) {
        let now = Instant::now();
        let tracker = self
            .storm_trackers
            .entry(app_id.to_string())
            .or_insert(RetryStormTracker {
                window_start: now,
                new_ports_in_window: 0,
                drop_mode_until: None,
            });
        if now.duration_since(tracker.window_start) > STORM_WINDOW {
            tracker.window_start = now;
            tracker.new_ports_in_window = 1;
        } else {
            tracker.new_ports_in_window = tracker.new_ports_in_window.saturating_add(1);
            if tracker.new_ports_in_window > STORM_NEW_PORT_THRESHOLD {
                tracker.drop_mode_until = Some(now + STORM_BLACKHOLE_DURATION);
            }
        }
    }

    fn is_in_retry_storm(&mut self, app_id: &str) -> bool {
        let now = Instant::now();
        let Some(tracker) = self.storm_trackers.get_mut(app_id) else {
            return false;
        };
        if let Some(until) = tracker.drop_mode_until {
            if now < until {
                return true;
            }
            tracker.drop_mode_until = None;
        }
        false
    }

    #[allow(clippy::too_many_arguments)]
    pub fn upsert_ntstat_flow(
        &mut self,
        flow_id: u64,
        pid: i32,
        epid: i32,
        pid_ident: Option<AppIdentity>,
        epid_ident: Option<AppIdentity>,
        proto: u8,
        local_port: u16,
        is_inactive: bool,
    ) -> bool {
        let Some(effective) =
            choose_effective_identity(&pid_ident, &epid_ident, &self.watched_rule_apps)
        else {
            return false;
        };

        if let Some(existing) = self.flows.get(&flow_id).cloned() {
            let prev_app_id = existing.identity.app_id.clone();
            let prev_port = existing.local_port;
            let prev_proto = existing.proto;
            let prev_active = !existing.is_inactive
                && existing.local_port > 0
                && (existing.proto == 6 || existing.proto == 17);

            let mut evicted_unused = Vec::new();
            if existing.pid != pid {
                self.dec_pid_ref(existing.pid, &mut evicted_unused);
                self.inc_pid_ref(pid);
            }
            let old_extra_epid = if existing.epid > 0 && existing.epid != existing.pid {
                existing.epid
            } else {
                0
            };
            let new_extra_epid = if epid > 0 && epid != pid { epid } else { 0 };
            if old_extra_epid != new_extra_epid {
                self.dec_pid_ref(old_extra_epid, &mut evicted_unused);
                self.inc_pid_ref(new_extra_epid);
            }

            let next_proto = if proto != 0 { proto } else { existing.proto };
            let next_port = if local_port > 0 {
                local_port
            } else {
                existing.local_port
            };
            let next_active =
                !is_inactive && next_port > 0 && (next_proto == 6 || next_proto == 17);

            if let Some(slot) = self.flows.get_mut(&flow_id) {
                slot.identity = effective.clone();
                slot.pid_identity = pid_ident;
                slot.epid_identity = epid_ident;
                slot.pid = pid;
                slot.epid = epid;
                slot.proto = next_proto;
                slot.local_port = next_port;
                slot.is_inactive = is_inactive;
            }

            let is_watched = self.watched_rule_apps.contains(&effective.app_id);
            let was_watched = self.watched_rule_apps.contains(&prev_app_id);
            if is_watched
                && self.ntstat_ready
                && next_active
                && (!prev_active || prev_port != next_port)
            {
                self.record_ruled_port_open(&effective.app_id);
            }

            let changed = prev_app_id != effective.app_id
                || prev_port != next_port
                || prev_proto != next_proto
                || prev_active != next_active;
            return (is_watched || was_watched) && changed;
        }

        self.inc_pid_ref(pid);
        if epid > 0 && epid != pid {
            self.inc_pid_ref(epid);
        }

        let now_active = !is_inactive && local_port > 0 && (proto == 6 || proto == 17);
        let is_watched = self.watched_rule_apps.contains(&effective.app_id);
        if is_watched && self.ntstat_ready && now_active {
            self.record_ruled_port_open(&effective.app_id);
        }

        self.flows.insert(
            flow_id,
            TrackedFlow {
                identity: effective,
                pid_identity: pid_ident,
                epid_identity: epid_ident,
                pid,
                epid,
                proto,
                local_port,
                is_inactive,
                is_preexisting: !self.ntstat_ready,
                created_at: Instant::now(),
                last_rx: None,
                last_tx: None,
            },
        );

        // Wake ShaperWorker immediately for watched apps even when `local_port == 0` at `socket()`
        // time so `pid_inet_ports(pid)` can catch `connect()` binding microseconds later.
        is_watched
    }

    pub fn record_ntstat_counts(&mut self, flow_id: u64, rx_bytes: u64, tx_bytes: u64) {
        let Some(flow) = self.flows.get_mut(&flow_id) else {
            return;
        };
        let (d_rx, d_tx) = match (flow.last_rx, flow.last_tx) {
            (Some(prx), Some(ptx)) => (rx_bytes.saturating_sub(prx), tx_bytes.saturating_sub(ptx)),
            _ if flow.is_preexisting => (0, 0),
            _ => (rx_bytes, tx_bytes),
        };
        flow.last_rx = Some(rx_bytes);
        flow.last_tx = Some(tx_bytes);

        if d_rx == 0 && d_tx == 0 {
            return;
        }

        let ident = flow.identity.clone();
        let pid = flow.pid;
        let entry = self
            .pending_ntstat_deltas
            .entry(ident.app_id.clone())
            .or_insert_with(|| (ident, 0, 0, Vec::new()));
        entry.1 = entry.1.saturating_add(d_rx);
        entry.2 = entry.2.saturating_add(d_tx);
        if pid > 0 && !entry.3.contains(&pid) {
            entry.3.push(pid);
        }
    }

    pub fn remove_ntstat_flow(&mut self, flow_id: u64) -> (bool, Vec<i32>) {
        let mut evicted_pids = Vec::new();
        let Some(flow) = self.flows.remove(&flow_id) else {
            return (false, evicted_pids);
        };
        self.dec_pid_ref(flow.pid, &mut evicted_pids);
        if flow.epid > 0 && flow.epid != flow.pid {
            self.dec_pid_ref(flow.epid, &mut evicted_pids);
        }
        let notify = self.watched_rule_apps.contains(&flow.identity.app_id)
            && !flow.is_inactive
            && flow.local_port > 0;
        (notify, evicted_pids)
    }

    pub fn flush_ntstat_sample(&mut self, elapsed_secs: f64) {
        let batch = std::mem::take(&mut self.pending_ntstat_deltas);
        self.apply_nettop_sample(batch, elapsed_secs);

        // Rebuild live socket PIDs on all tracked apps (clearing exited PIDs when flows reach 0)
        let mut live_pids_by_app: HashMap<String, Vec<i32>> = HashMap::new();
        for flow in self.flows.values() {
            if flow.pid > 0 && !flow.is_inactive {
                let list = live_pids_by_app
                    .entry(flow.identity.app_id.clone())
                    .or_default();
                if !list.contains(&flow.pid) {
                    list.push(flow.pid);
                }
            }
        }
        for (app_id, counter) in &mut self.apps {
            counter.pids = live_pids_by_app.remove(app_id).unwrap_or_default();
        }
        self.prune_stale_running_pids();
    }

    pub fn update_global(
        &mut self,
        rx_bps: u64,
        tx_bps: u64,
        d_rx: u64,
        d_tx: u64,
        primary_if: String,
    ) {
        self.primary_interface = primary_if;
        self.global_rx_bps = rx_bps;
        self.global_tx_bps = tx_bps;
        self.session_rx_bytes = self.session_rx_bytes.saturating_add(d_rx);
        self.session_tx_bytes = self.session_tx_bytes.saturating_add(d_tx);
        if d_rx > 0 || d_tx > 0 {
            if let Some(ref stats) = self.stats {
                stats.record_global(d_rx, d_tx);
            }
        }
        if self.history.len() >= HISTORY_LEN {
            self.history.pop_front();
        }
        self.history.push_back(SpeedPoint { rx_bps, tx_bps });
    }

    pub fn apply_nettop_sample(
        &mut self,
        sample: HashMap<String, (AppIdentity, u64, u64, Vec<i32>)>,
        elapsed_secs: f64,
    ) {
        let now = Instant::now();
        let now_ms = now_unix_ms();
        let scale = if elapsed_secs > 0.2 {
            1.0 / elapsed_secs
        } else {
            1.0
        };

        // Reset instant rates for existing apps before applying new sample
        for counter in self.apps.values_mut() {
            counter.rx_bps = 0;
            counter.tx_bps = 0;
        }

        for (app_id, (ident, rx, tx, pids)) in sample {
            if rx > 0 || tx > 0 {
                if let Some(ref stats) = self.stats {
                    stats.record_app(&ident, rx, tx, now_ms);
                }
            }
            let rx_bps = ((rx as f64) * scale) as u64;
            let tx_bps = ((tx as f64) * scale) as u64;
            let entry = self.apps.entry(app_id).or_insert_with(|| AppCounters {
                identity: ident,
                rx_bps: 0,
                tx_bps: 0,
                session_rx_bytes: 0,
                session_tx_bytes: 0,
                pids: Vec::new(),
                last_seen: now,
                last_active_unix_ms: 0,
            });
            entry.rx_bps = rx_bps;
            entry.tx_bps = tx_bps;
            entry.session_rx_bytes = entry.session_rx_bytes.saturating_add(rx);
            entry.session_tx_bytes = entry.session_tx_bytes.saturating_add(tx);
            if rx > 0 || tx > 0 {
                entry.last_active_unix_ms = now_ms;
            }
            if !pids.is_empty() {
                entry.pids = pids;
            }
            entry.last_seen = now;
        }

        self.apps.retain(|_, v| {
            v.session_rx_bytes > 0
                || v.session_tx_bytes > 0
                || now.duration_since(v.last_seen) < STALE_APP_TTL
        });

        if self.apps.len() > MAX_TRACKED_APPS {
            let mut ranked: Vec<(String, bool, u64, u64)> = self
                .apps
                .iter()
                .map(|(id, v)| {
                    (
                        id.clone(),
                        v.rx_bps > 0 || v.tx_bps > 0,
                        v.last_active_unix_ms,
                        v.session_rx_bytes.saturating_add(v.session_tx_bytes),
                    )
                })
                .collect();
            ranked.sort_by(|a, b| {
                b.1.cmp(&a.1)
                    .then_with(|| b.2.cmp(&a.2))
                    .then_with(|| b.3.cmp(&a.3))
            });
            for (evict_id, _, _, _) in ranked.into_iter().skip(MAX_TRACKED_APPS) {
                self.apps.remove(&evict_id);
            }
        }
    }

    pub fn update_running_pids(&mut self, pid_map: HashMap<String, (AppIdentity, Vec<i32>)>) {
        self.running_pids_by_app = pid_map;
    }

    pub fn collect_shaper_inputs(&mut self, rule_app_ids: &[String]) -> HashMap<String, AppSyncInput> {
        let mut out: HashMap<String, AppSyncInput> = HashMap::with_capacity(rule_app_ids.len());

        for app_id in rule_app_ids {
            let mut pids = Vec::new();
            if let Some((_, running_pids)) = self.running_pids_by_app.get(app_id) {
                for &pid in running_pids {
                    if pid > 0 && !pids.contains(&pid) {
                        pids.push(pid);
                    }
                }
            }
            if let Some(counter) = self.apps.get(app_id) {
                for &pid in &counter.pids {
                    if pid > 0 && !pids.contains(&pid) {
                        pids.push(pid);
                    }
                }
            }
            let storm_blackhole = self.is_in_retry_storm(app_id);
            out.insert(
                app_id.clone(),
                AppSyncInput {
                    tcp_ports: BTreeSet::new(),
                    udp_ports: BTreeSet::new(),
                    pids,
                    storm_blackhole,
                },
            );
        }

        for flow in self.flows.values() {
            let Some(inp) = out.get_mut(&flow.identity.app_id) else {
                continue;
            };
            if flow.pid > 0 && !inp.pids.contains(&flow.pid) {
                inp.pids.push(flow.pid);
            }
            if !flow.is_inactive && flow.local_port > 0 {
                if flow.proto == 6 {
                    inp.tcp_ports.insert(flow.local_port);
                } else if flow.proto == 17 {
                    inp.udp_ports.insert(flow.local_port);
                }
            }
        }

        out
    }

    fn live_flow_pids(&self, app_id: &str) -> Vec<i32> {
        let mut pids = Vec::new();
        for flow in self.flows.values() {
            if flow.identity.app_id == app_id && flow.pid > 0 && !flow.is_inactive {
                if !pids.contains(&flow.pid) {
                    pids.push(flow.pid);
                }
            }
        }
        pids
    }

    pub fn to_snapshot(&self, shaper: &ShaperEngine) -> DaemonSnapshot {
        let mut entries: HashMap<String, AppTrafficEntry> = HashMap::new();

        for (app_id, counter) in &self.apps {
            let rule = shaper.rules.get(app_id).cloned();
            let flow_pids = self.live_flow_pids(app_id);
            let pids = if !flow_pids.is_empty() {
                flow_pids
            } else {
                self.running_pids_by_app
                    .get(app_id)
                    .map(|(_, p)| p.clone())
                    .unwrap_or_else(|| counter.pids.clone())
            };
            let active_ports_count = shaper.active_ports_by_app.get(app_id).copied().unwrap_or(0);
            entries.insert(
                app_id.clone(),
                AppTrafficEntry {
                    app_id: app_id.clone(),
                    name: counter.identity.name.clone(),
                    bundle_path: counter.identity.bundle_path.clone(),
                    rx_bps: counter.rx_bps,
                    tx_bps: counter.tx_bps,
                    session_rx_bytes: counter.session_rx_bytes,
                    session_tx_bytes: counter.session_tx_bytes,
                    pids,
                    active_ports_count,
                    rule,
                    last_active_unix_ms: counter.last_active_unix_ms,
                },
            );
        }

        // Ensure ruled apps remain visible even if they currently have 0 traffic
        for (app_id, rule) in &shaper.rules {
            if entries.contains_key(app_id) {
                continue;
            }
            let flow_pids = self.live_flow_pids(app_id);
            let (name, bundle_path, pids) =
                if let Some((ident, p)) = self.running_pids_by_app.get(app_id) {
                    let chosen_pids = if !flow_pids.is_empty() {
                        flow_pids
                    } else {
                        p.clone()
                    };
                    (ident.name.clone(), ident.bundle_path.clone(), chosen_pids)
                } else {
                    let fallback_name = app_id
                        .strip_prefix("bin:")
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| {
                            std::path::Path::new(app_id)
                                .file_stem()
                                .and_then(|s| s.to_str())
                                .unwrap_or(app_id)
                                .to_string()
                        });
                    let bp = if app_id.ends_with(".app") {
                        Some(app_id.clone())
                    } else {
                        None
                    };
                    (fallback_name, bp, flow_pids)
                };

            let active_ports_count = shaper.active_ports_by_app.get(app_id).copied().unwrap_or(0);
            entries.insert(
                app_id.clone(),
                AppTrafficEntry {
                    app_id: app_id.clone(),
                    name,
                    bundle_path,
                    rx_bps: 0,
                    tx_bps: 0,
                    session_rx_bytes: 0,
                    session_tx_bytes: 0,
                    pids,
                    active_ports_count,
                    rule: Some(rule.clone()),
                    last_active_unix_ms: 0,
                },
            );
        }

        let mut list: Vec<AppTrafficEntry> = entries
            .into_values()
            .filter(|e| {
                e.rule.is_some()
                    || e.rx_bps > 0
                    || e.tx_bps > 0
                    || e.session_rx_bytes > 0
                    || e.session_tx_bytes > 0
            })
            .collect();

        list.sort_by(|a, b| {
            let a_speed = a.rx_bps.saturating_add(a.tx_bps);
            let b_speed = b.rx_bps.saturating_add(b.tx_bps);
            b_speed
                .cmp(&a_speed)
                .then_with(|| b.rule.is_some().cmp(&a.rule.is_some()))
                .then_with(|| b.last_active_unix_ms.cmp(&a.last_active_unix_ms))
                .then_with(|| {
                    (b.session_rx_bytes.saturating_add(b.session_tx_bytes))
                        .cmp(&(a.session_rx_bytes.saturating_add(a.session_tx_bytes)))
                })
                .then_with(|| a.name.cmp(&b.name))
        });

        if list.len() > MAX_SNAPSHOT_APPS {
            list.truncate(MAX_SNAPSHOT_APPS);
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
            apps: list,
            global_rule: shaper.global_rule.clone(),
        }
    }
}

struct NtstatCollector {
    monitor: Arc<Mutex<MonitorState>>,
    shaper_tx: Sender<ShaperSignal>,
    pid_cache: HashMap<i32, AppIdentity>,
}

impl NtstatCollector {
    fn resolve_cached(&mut self, pid: i32, fallback_name: Option<&str>) -> Option<AppIdentity> {
        if pid <= 0 {
            return None;
        }
        if let Some(cached) = self.pid_cache.get(&pid) {
            return Some(cached.clone());
        }
        if let Some(path) = ffi::pid_path(pid) {
            if let Some(ident) = process::resolve_app_identity(&path) {
                if self.pid_cache.len() >= MAX_PID_CACHE_ENTRIES {
                    self.pid_cache.clear();
                }
                self.pid_cache.insert(pid, ident.clone());
                return Some(ident);
            }
        }
        if let Some(name) = fallback_name {
            let clean = name.trim();
            if !clean.is_empty() {
                return Some(AppIdentity {
                    app_id: format!("bin:{clean}"),
                    name: clean.to_string(),
                    bundle_path: None,
                });
            }
        }
        None
    }
}

impl NtstatHandler for NtstatCollector {
    fn on_desc(&mut self, desc: NtstatFlowDesc<'_>) {
        let fallback = if desc.proc_name.is_empty() {
            None
        } else {
            Some(desc.proc_name)
        };
        let pid_ident = self.resolve_cached(desc.pid, fallback);
        let epid_ident = if desc.epid > 0 && desc.epid != desc.pid {
            self.resolve_cached(desc.epid, None)
        } else {
            None
        };

        let should_notify = if let Ok(mut guard) = self.monitor.lock() {
            guard.upsert_ntstat_flow(
                desc.flow_id,
                desc.pid,
                desc.epid,
                pid_ident,
                epid_ident,
                desc.proto,
                desc.local_port,
                desc.is_inactive,
            )
        } else {
            false
        };

        if should_notify {
            let _ = self.shaper_tx.send(ShaperSignal::FlowChanged);
        }
    }

    fn on_counts(&mut self, flow_id: u64, rx_bytes: u64, tx_bytes: u64) {
        if let Ok(mut guard) = self.monitor.lock() {
            guard.record_ntstat_counts(flow_id, rx_bytes, tx_bytes);
        }
    }

    fn on_removed(&mut self, flow_id: u64) {
        let (should_notify, evicted_pids) = if let Ok(mut guard) = self.monitor.lock() {
            guard.remove_ntstat_flow(flow_id)
        } else {
            (false, Vec::new())
        };

        for pid in evicted_pids {
            self.pid_cache.remove(&pid);
        }

        if should_notify {
            let _ = self.shaper_tx.send(ShaperSignal::FlowChanged);
        }
    }

    fn on_ready(&mut self) {
        if let Ok(mut guard) = self.monitor.lock() {
            guard.mark_ntstat_ready();
        }
        let _ = self.shaper_tx.send(ShaperSignal::FlowChanged);
    }
}

pub fn start_ntstat_collector(
    monitor: Arc<Mutex<MonitorState>>,
    shaper_tx: Sender<ShaperSignal>,
) -> Option<Arc<NtstatStream>> {
    let collector = NtstatCollector {
        monitor,
        shaper_tx,
        pid_cache: HashMap::with_capacity(256),
    };
    NtstatStream::start(collector).map(Arc::new)
}

fn sleep_interruptible(total: Duration, running: &AtomicBool) -> bool {
    let step = Duration::from_millis(50);
    let mut remaining = total;
    while !remaining.is_zero() {
        if !running.load(Ordering::Relaxed) {
            return false;
        }
        let chunk = remaining.min(step);
        std::thread::sleep(chunk);
        remaining = remaining.saturating_sub(chunk);
    }
    running.load(Ordering::Relaxed)
}

pub fn spawn_interface_sampler(
    monitor: Arc<Mutex<MonitorState>>,
    stats_store: Arc<StatsStore>,
    running: Arc<AtomicBool>,
    ntstat_stream: Option<Weak<NtstatStream>>,
) -> std::thread::JoinHandle<()> {
    let is_ntstat_mode = ntstat_stream.is_some();
    std::thread::spawn(move || {
        let mut prev = ffi::global_if_bytes();
        let mut prev_time = Instant::now();
        let mut tick_count: u64 = 0;

        while running.load(Ordering::Relaxed) {
            if let Some(ref weak) = ntstat_stream {
                if !sleep_interruptible(Duration::from_millis(900), &running) {
                    break;
                }
                if let Some(stream) = weak.upgrade() {
                    stream.request_update();
                }
                if !sleep_interruptible(Duration::from_millis(100), &running) {
                    break;
                }
            } else if !sleep_interruptible(Duration::from_secs(1), &running) {
                break;
            }

            let now = Instant::now();
            let dt = now.duration_since(prev_time).as_secs_f64().max(0.1);
            prev_time = now;

            if let Some((rx, tx, primary_if)) = ffi::global_if_bytes() {
                if let Some((prx, ptx, _)) = prev {
                    let d_rx = rx.saturating_sub(prx);
                    let d_tx = tx.saturating_sub(ptx);
                    let rx_bps = ((d_rx as f64) / dt) as u64;
                    let tx_bps = ((d_tx as f64) / dt) as u64;
                    if let Ok(mut guard) = monitor.lock() {
                        guard.update_global(rx_bps, tx_bps, d_rx, d_tx, primary_if.clone());
                        if is_ntstat_mode {
                            guard.flush_ntstat_sample(dt);
                        }
                    }
                } else if let Ok(mut guard) = monitor.lock() {
                    guard.primary_interface = primary_if.clone();
                    if is_ntstat_mode {
                        guard.flush_ntstat_sample(dt);
                    }
                }
                prev = Some((rx, tx, primary_if));
            } else if is_ntstat_mode {
                if let Ok(mut guard) = monitor.lock() {
                    guard.flush_ntstat_sample(dt);
                }
            }

            stats_store.maybe_flush();

            // Fallback mode only: poll full PID table every 2s when ntstat is unavailable.
            if !is_ntstat_mode {
                if tick_count % 2 == 0 {
                    let pid_map = process::snapshot_running_app_pids();
                    if let Ok(mut guard) = monitor.lock() {
                        guard.update_running_pids(pid_map);
                    }
                }
                tick_count = tick_count.wrapping_add(1);
            }
        }
    })
}

pub fn spawn_nettop_collector(
    monitor: Arc<Mutex<MonitorState>>,
    running: Arc<AtomicBool>,
    child_pid_out: Arc<AtomicI32>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        while running.load(Ordering::Relaxed) {
            let Some((master_fd, slave_fd)) = ffi::open_pty() else {
                std::thread::sleep(Duration::from_secs(2));
                continue;
            };
            let mut master_file = unsafe { std::fs::File::from_raw_fd(master_fd) };
            let slave_stdio = unsafe { Stdio::from_raw_fd(slave_fd) };

            let Ok(mut child) = Command::new("/usr/bin/nettop")
                .args(["-P", "-L", "0", "-s", "1", "-n", "-d", "-J", "bytes_in,bytes_out"])
                .stdin(Stdio::piped())
                .stdout(slave_stdio)
                .stderr(Stdio::null())
                .spawn()
            else {
                std::thread::sleep(Duration::from_secs(2));
                continue;
            };
            // Keep stdin pipe open so macOS nettop does not spin on immediate EOF from /dev/null.
            let child_stdin = child.stdin.take();
            child_pid_out.store(child.id() as i32, Ordering::Relaxed);

            let master_raw_fd = master_file.as_raw_fd();
            let mut buf: Vec<u8> = Vec::with_capacity(16384);
            let mut tmp = [0u8; 8192];
            let mut current_sample: HashMap<String, (AppIdentity, u64, u64, Vec<i32>)> =
                HashMap::new();
            let mut header_count: u64 = 0;
            let mut has_pending_rows = false;
            let mut last_commit = Instant::now();

            let commit_sample = |current_sample: &mut HashMap<String, (AppIdentity, u64, u64, Vec<i32>)>,
                                 has_pending_rows: &mut bool,
                                 last_commit: &mut Instant,
                                 header_count: u64| {
                let now = Instant::now();
                let dt = now.duration_since(*last_commit).as_secs_f64();
                *last_commit = now;
                let batch = std::mem::take(current_sample);
                *has_pending_rows = false;
                // Sample 1 (between header 1 and header 2) is cumulative since boot;
                // discard its byte counters and only apply delta samples (header_count >= 2).
                if header_count >= 2 {
                    if let Ok(mut guard) = monitor.lock() {
                        guard.apply_nettop_sample(batch, dt);
                    }
                }
            };

            while running.load(Ordering::Relaxed) {
                let timeout_ms = if has_pending_rows { 50 } else { 200 };
                match ffi::poll_read(master_raw_fd, timeout_ms) {
                    0 => {
                        if has_pending_rows {
                            commit_sample(
                                &mut current_sample,
                                &mut has_pending_rows,
                                &mut last_commit,
                                header_count,
                            );
                        }
                        continue;
                    }
                    rc if rc < 0 => break,
                    _ => {}
                }

                let n = match master_file.read(&mut tmp) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                buf.extend_from_slice(&tmp[..n]);

                while let Some(nl_pos) = buf.iter().position(|&b| b == b'\n') {
                    let line_bytes: Vec<u8> = buf.drain(..=nl_pos).collect();
                    let line = String::from_utf8_lossy(&line_bytes);
                    let trimmed = line.trim();
                    if trimmed.is_empty() {
                        continue;
                    }
                    if trimmed.starts_with(',') {
                        if has_pending_rows {
                            commit_sample(
                                &mut current_sample,
                                &mut has_pending_rows,
                                &mut last_commit,
                                header_count,
                            );
                        }
                        header_count += 1;
                        continue;
                    }

                    let parts: Vec<&str> = trimmed.split(',').collect();
                    if parts.len() < 3 {
                        continue;
                    }
                    let Some((proc_label, pid_str)) = parts[0].rsplit_once('.') else {
                        continue;
                    };
                    let Ok(pid) = pid_str.parse::<i32>() else {
                        continue;
                    };
                    let rx: u64 = parts[1].trim().parse().unwrap_or(0);
                    let tx: u64 = parts[2].trim().parse().unwrap_or(0);

                    if let Some(ident) = process::resolve_pid_identity(pid, Some(proc_label)) {
                        let entry = current_sample
                            .entry(ident.app_id.clone())
                            .or_insert_with(|| (ident, 0, 0, Vec::new()));
                        entry.1 = entry.1.saturating_add(rx);
                        entry.2 = entry.2.saturating_add(tx);
                        if !entry.3.contains(&pid) {
                            entry.3.push(pid);
                        }
                        has_pending_rows = true;
                    }
                }
            }

            drop(child_stdin);
            child_pid_out.store(0, Ordering::Relaxed);
            let _ = child.kill();
            let _ = child.wait();
            if running.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_secs(2));
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::AppRule;

    fn make_ident(name: &str) -> AppIdentity {
        AppIdentity {
            app_id: format!("bin:{name}"),
            name: name.to_string(),
            bundle_path: None,
        }
    }

    fn make_app_ident(bundle_path: &str, name: &str) -> AppIdentity {
        AppIdentity {
            app_id: bundle_path.to_string(),
            name: name.to_string(),
            bundle_path: Some(bundle_path.to_string()),
        }
    }

    #[test]
    fn snapshot_retains_lru_idle_apps_past_50_limit() {
        let mut monitor = MonitorState::new();
        let mut shaper = ShaperEngine::new(true);
        let now = Instant::now();

        for i in 0..60u64 {
            let id = format!("bin:idle_{i:02}");
            monitor.apps.insert(
                id.clone(),
                AppCounters {
                    identity: make_ident(&format!("idle_{i:02}")),
                    rx_bps: 0,
                    tx_bps: 0,
                    session_rx_bytes: 1000,
                    session_tx_bytes: 0,
                    pids: vec![100 + i as i32],
                    last_seen: now,
                    last_active_unix_ms: 1_000_000 + i * 100,
                },
            );
        }

        // Two live apps and one ruled idle app
        monitor.apps.insert(
            "bin:live_fast".to_string(),
            AppCounters {
                identity: make_ident("live_fast"),
                rx_bps: 5000,
                tx_bps: 0,
                session_rx_bytes: 5000,
                session_tx_bytes: 0,
                pids: vec![1],
                last_seen: now,
                last_active_unix_ms: 500,
            },
        );
        monitor.apps.insert(
            "bin:live_slow".to_string(),
            AppCounters {
                identity: make_ident("live_slow"),
                rx_bps: 1000,
                tx_bps: 0,
                session_rx_bytes: 1000,
                session_tx_bytes: 0,
                pids: vec![2],
                last_seen: now,
                last_active_unix_ms: 500,
            },
        );
        shaper.set_rule(AppRule {
            app_id: "bin:idle_00".to_string(),
            download_limit_bps: Some(100_000),
            upload_limit_bps: None,
            blocked: false,
        });

        let snap = monitor.to_snapshot(&shaper);
        assert_eq!(snap.apps.len(), MAX_SNAPSHOT_APPS);
        assert_eq!(snap.apps[0].app_id, "bin:live_fast");
        assert_eq!(snap.apps[1].app_id, "bin:live_slow");
        assert_eq!(snap.apps[2].app_id, "bin:idle_00");
        // Remaining idle slots are sorted by last_active_unix_ms descending (idle_59 .. idle_13)
        assert_eq!(snap.apps[3].app_id, "bin:idle_59");
        assert_eq!(snap.apps[4].app_id, "bin:idle_58");
        assert_eq!(snap.apps[49].app_id, "bin:idle_13");
    }

    #[test]
    fn zero_byte_sample_does_not_refresh_lru() {
        let mut monitor = MonitorState::new();
        let mut first = HashMap::new();
        first.insert("bin:app".to_string(), (make_ident("app"), 128, 0, vec![42]));
        monitor.apply_nettop_sample(first, 1.0);
        let t1 = monitor.apps["bin:app"].last_active_unix_ms;
        assert!(t1 > 0);

        std::thread::sleep(Duration::from_millis(5));

        let mut zero_sample = HashMap::new();
        zero_sample.insert("bin:app".to_string(), (make_ident("app"), 0, 0, vec![42]));
        monitor.apply_nettop_sample(zero_sample, 1.0);
        assert_eq!(monitor.apps["bin:app"].last_active_unix_ms, t1);

        std::thread::sleep(Duration::from_millis(5));

        let mut second = HashMap::new();
        second.insert("bin:app".to_string(), (make_ident("app"), 0, 64, vec![42]));
        monitor.apply_nettop_sample(second, 1.0);
        assert!(monitor.apps["bin:app"].last_active_unix_ms > t1);
    }

    #[test]
    fn ntstat_preexisting_vs_post_ready_byte_deltas_and_port_lifecycle() {
        let mut monitor = MonitorState::new();
        let mut watched = HashSet::new();
        watched.insert("bin:curl".to_string());
        monitor.set_watched_rules(watched);

        // Pre-existing flow before `mark_ntstat_ready`: initial cumulative counter must set baseline (0 delta).
        assert!(!monitor.upsert_ntstat_flow(
            1,
            100,
            0,
            Some(make_ident("ssh")),
            None,
            6,
            51000,
            false
        ));
        monitor.record_ntstat_counts(1, 50_000_000, 10_000_000);
        monitor.flush_ntstat_sample(1.0);
        assert!(!monitor.apps.contains_key("bin:ssh"));

        // Subsequent delta on pre-existing flow counts normally.
        monitor.record_ntstat_counts(1, 50_001_024, 10_000_512);
        monitor.flush_ntstat_sample(1.0);
        assert_eq!(monitor.apps["bin:ssh"].session_rx_bytes, 1024);
        assert_eq!(monitor.apps["bin:ssh"].session_tx_bytes, 512);

        // Mark initial sweep complete; post-ready short-lived ruled flow counts from 0 immediately.
        monitor.mark_ntstat_ready();
        assert!(monitor.upsert_ntstat_flow(
            2,
            200,
            0,
            Some(make_ident("curl")),
            None,
            6,
            59300,
            false
        ));
        let inputs = monitor.collect_shaper_inputs(&["bin:curl".to_string()]);
        assert!(inputs["bin:curl"].tcp_ports.contains(&59300));

        monitor.record_ntstat_counts(2, 4096, 256);
        monitor.flush_ntstat_sample(1.0);
        assert_eq!(monitor.apps["bin:curl"].session_rx_bytes, 4096);
        assert_eq!(monitor.apps["bin:curl"].session_tx_bytes, 256);

        let (notify_rm, evicted) = monitor.remove_ntstat_flow(2);
        assert!(notify_rm);
        assert_eq!(evicted, vec![200]);
        let inputs_after = monitor.collect_shaper_inputs(&["bin:curl".to_string()]);
        assert!(!inputs_after["bin:curl"].tcp_ports.contains(&59300));
    }

    #[test]
    fn epid_attributes_system_xpc_flow_to_ruled_parent_app() {
        let mut monitor = MonitorState::new();
        monitor.mark_ntstat_ready();

        let mut watched = HashSet::new();
        watched.insert("/Applications/Foo.app".to_string());
        monitor.set_watched_rules(watched);

        let webkit_xpc = make_app_ident(
            "/System/Library/Frameworks/WebKit.framework/XPCServices/com.apple.WebKit.Networking.xpc",
            "com.apple.WebKit.Networking",
        );
        let foo_app = make_app_ident("/Applications/Foo.app", "Foo");

        let notify = monitor.upsert_ntstat_flow(
            10,
            501,
            502,
            Some(webkit_xpc),
            Some(foo_app),
            6,
            60123,
            false,
        );
        assert!(notify);
        let inputs = monitor.collect_shaper_inputs(&["/Applications/Foo.app".to_string()]);
        assert!(inputs["/Applications/Foo.app"].tcp_ports.contains(&60123));
    }

    #[test]
    fn exited_app_pids_are_cleared_after_last_flow_closes() {
        let mut monitor = MonitorState::new();
        monitor.mark_ntstat_ready();
        let mut watched = HashSet::new();
        watched.insert("bin:curl".to_string());
        monitor.set_watched_rules(watched);

        monitor.upsert_ntstat_flow(7, 4242, 0, Some(make_ident("curl")), None, 6, 59999, false);
        monitor.record_ntstat_counts(7, 1000, 100);
        monitor.flush_ntstat_sample(1.0);
        assert_eq!(monitor.apps["bin:curl"].pids, vec![4242]);

        let _ = monitor.remove_ntstat_flow(7);
        monitor.flush_ntstat_sample(1.0);
        // App entry kept for session totals, but its dead PID must not linger (PID reuse safety).
        assert!(monitor.apps["bin:curl"].pids.is_empty());
        let inputs = monitor.collect_shaper_inputs(&["bin:curl".to_string()]);
        assert!(inputs["bin:curl"].pids.is_empty());
        assert!(inputs["bin:curl"].tcp_ports.is_empty());
    }

    #[test]
    fn stale_running_pids_are_pruned_in_ntstat_mode() {
        let mut monitor = MonitorState::new();
        let mut watched = HashSet::new();
        watched.insert("bin:definitely_not_this_process".to_string());
        monitor.set_watched_rules(watched);
        let mut pid_map = HashMap::new();
        pid_map.insert(
            "bin:definitely_not_this_process".to_string(),
            (make_ident("definitely_not_this_process"), vec![std::process::id() as i32, 999_999]),
        );
        monitor.update_running_pids(pid_map);
        monitor.mark_ntstat_ready();
        // Our own PID resolves to the test binary, 999_999 doesn't exist: both must be dropped.
        assert!(monitor.running_pids_by_app.is_empty());
        assert!(!process::pid_belongs_to_app(999_999, "bin:anything"));
    }

    #[test]
    fn unbound_watched_flow_triggers_fast_probe() {
        let mut monitor = MonitorState::new();
        monitor.mark_ntstat_ready();
        let mut watched = HashSet::new();
        watched.insert("bin:late".to_string());
        monitor.set_watched_rules(watched);
        assert!(monitor.upsert_ntstat_flow(55, 777, 0, Some(make_ident("late")), None, 6, 0, false));
        assert!(monitor.has_recent_unbound_ruled_flows());
        monitor.upsert_ntstat_flow(55, 777, 0, Some(make_ident("late")), None, 6, 61234, false);
        assert!(!monitor.has_recent_unbound_ruled_flows());
    }

    #[test]
    fn retry_storm_triggers_temporary_blackhole_mode() {
        let mut monitor = MonitorState::new();
        monitor.mark_ntstat_ready();
        let mut watched = HashSet::new();
        watched.insert("bin:rogue".to_string());
        monitor.set_watched_rules(watched);

        for i in 0..=STORM_NEW_PORT_THRESHOLD {
            let port = 40000 + i as u16;
            monitor.upsert_ntstat_flow(
                100 + i as u64,
                999,
                0,
                Some(make_ident("rogue")),
                None,
                6,
                port,
                false,
            );
        }

        let inputs = monitor.collect_shaper_inputs(&["bin:rogue".to_string()]);
        assert!(inputs["bin:rogue"].storm_blackhole);
    }
}
