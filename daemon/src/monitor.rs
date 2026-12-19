use std::collections::{HashMap, VecDeque};
use std::io::Read;
use std::os::unix::io::{AsRawFd, FromRawFd};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::ffi;
use crate::process::{self, AppIdentity};
use crate::protocol::{AppTrafficEntry, DaemonSnapshot, SpeedPoint};
use crate::shaper::ShaperEngine;

const HISTORY_LEN: usize = 60;
const STALE_APP_TTL: Duration = Duration::from_secs(15);
const MAX_SNAPSHOT_APPS: usize = 50;
const MAX_TRACKED_APPS: usize = 200;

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
}

impl MonitorState {
    pub fn new() -> Self {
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
        }
    }

    pub fn update_global(&mut self, rx_bps: u64, tx_bps: u64, d_rx: u64, d_tx: u64, primary_if: String) {
        self.primary_interface = primary_if;
        self.global_rx_bps = rx_bps;
        self.global_tx_bps = tx_bps;
        self.session_rx_bytes = self.session_rx_bytes.saturating_add(d_rx);
        self.session_tx_bytes = self.session_tx_bytes.saturating_add(d_tx);
        if self.history.len() >= HISTORY_LEN {
            self.history.pop_front();
        }
        self.history.push_back(SpeedPoint { rx_bps, tx_bps });
    }

    pub fn apply_nettop_sample(&mut self, sample: HashMap<String, (AppIdentity, u64, u64, Vec<i32>)>, elapsed_secs: f64) {
        let now = Instant::now();
        let now_ms = now_unix_ms();
        let scale = if elapsed_secs > 0.2 { 1.0 / elapsed_secs } else { 1.0 };

        // Reset instant rates for existing apps before applying new sample
        for counter in self.apps.values_mut() {
            counter.rx_bps = 0;
            counter.tx_bps = 0;
        }

        for (app_id, (ident, rx, tx, pids)) in sample {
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

    pub fn pids_for_rules(&self, shaper: &ShaperEngine) -> HashMap<String, Vec<i32>> {
        let mut out = HashMap::new();
        for app_id in shaper.rules.keys() {
            let mut merged: Vec<i32> = Vec::new();
            if let Some((_, pids)) = self.running_pids_by_app.get(app_id) {
                merged.extend(pids.iter().copied());
            }
            if let Some(counter) = self.apps.get(app_id) {
                for &pid in &counter.pids {
                    if !merged.contains(&pid) {
                        merged.push(pid);
                    }
                }
            }
            out.insert(app_id.clone(), merged);
        }
        out
    }

    pub fn to_snapshot(&self, shaper: &ShaperEngine) -> DaemonSnapshot {
        let mut entries: HashMap<String, AppTrafficEntry> = HashMap::new();

        for (app_id, counter) in &self.apps {
            let rule = shaper.rules.get(app_id).cloned();
            let pids = self
                .running_pids_by_app
                .get(app_id)
                .map(|(_, p)| p.clone())
                .unwrap_or_else(|| counter.pids.clone());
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
            let (name, bundle_path, pids) = if let Some((ident, p)) = self.running_pids_by_app.get(app_id) {
                (ident.name.clone(), ident.bundle_path.clone(), p.clone())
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
                (fallback_name, bp, Vec::new())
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
            .filter(|e| e.rule.is_some() || e.rx_bps > 0 || e.tx_bps > 0 || e.session_rx_bytes > 0 || e.session_tx_bytes > 0)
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
        }
    }
}

pub fn spawn_interface_sampler(
    monitor: Arc<Mutex<MonitorState>>,
    running: Arc<AtomicBool>,
) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut prev = ffi::global_if_bytes();
        let mut prev_time = Instant::now();
        let mut tick_count: u64 = 0;

        while running.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_secs(1));
            if !running.load(Ordering::Relaxed) {
                break;
            }
            let now = Instant::now();
            let dt = now.duration_since(prev_time).as_secs_f64().max(0.1);

            if let Some((rx, tx, primary_if)) = ffi::global_if_bytes() {
                if let Some((prx, ptx, _)) = prev {
                    let d_rx = rx.saturating_sub(prx);
                    let d_tx = tx.saturating_sub(ptx);
                    let rx_bps = ((d_rx as f64) / dt) as u64;
                    let tx_bps = ((d_tx as f64) / dt) as u64;
                    if let Ok(mut guard) = monitor.lock() {
                        guard.update_global(rx_bps, tx_bps, d_rx, d_tx, primary_if.clone());
                    }
                } else if let Ok(mut guard) = monitor.lock() {
                    guard.primary_interface = primary_if.clone();
                }
                prev = Some((rx, tx, primary_if));
                prev_time = now;
            }

            if tick_count % 2 == 0 {
                let pid_map = process::snapshot_running_app_pids();
                if let Ok(mut guard) = monitor.lock() {
                    guard.update_running_pids(pid_map);
                }
            }
            tick_count = tick_count.wrapping_add(1);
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
}
