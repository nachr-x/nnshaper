mod config;
#[cfg(target_os = "macos")]
mod monitor;
#[cfg(target_os = "macos")]
mod server;
#[cfg(target_os = "macos")]
mod shaper;
mod stats;

#[cfg(target_os = "windows")]
#[path = "windows/monitor.rs"]
mod monitor;
#[cfg(target_os = "windows")]
#[path = "windows/server.rs"]
mod server;
#[cfg(target_os = "windows")]
#[path = "windows/shaper.rs"]
mod shaper;
#[cfg(target_os = "windows")]
#[path = "windows/windivert.rs"]
mod windivert;
#[cfg(target_os = "windows")]
#[path = "windows/wfp.rs"]
mod wfp;
#[cfg(target_os = "windows")]
#[path = "windows/service.rs"]
mod service;

#[cfg(target_os = "macos")]
pub(crate) use nnshaperd::{ffi, process, protocol};
#[cfg(target_os = "windows")]
pub(crate) use nnshaperd::{process, protocol};

#[cfg(target_os = "windows")]
fn main() {
    service::windows_entry();
}

#[cfg(target_os = "macos")]
fn main() {
    macos_impl::main();
}

#[cfg(target_os = "macos")]
mod macos_impl {
use super::{config, monitor, process, server, shaper, stats};

use std::collections::{HashMap, HashSet};
use std::env;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use monitor::{MonitorState, ShaperSignal};
use shaper::ShaperEngine;

const DEFAULT_SOCKET_PATH: &str = "/var/run/nnshaper.sock";
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;

/// Leading-edge token bucket for `pfctl` invocations:
/// allows up to 2 immediate 0ms back-to-back syncs (single connection + startup burst),
/// then enforces a 20ms minimum coalescing interval (capping sustained `pfctl` to <= 50/sec).
const SHAPER_COOLDOWN: Duration = Duration::from_millis(20);
const SHAPER_BURST_TOKENS: u32 = 2;
const UNBOUND_PROBE_INTERVAL: Duration = Duration::from_millis(25);

static RUNNING_FLAG: AtomicBool = AtomicBool::new(true);

extern "C" fn handle_signal(_sig: i32) {
    RUNNING_FLAG.store(false, Ordering::Relaxed);
}

extern "C" {
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    fn kill(pid: i32, sig: i32) -> i32;
}

fn sync_shaper_once(monitor: &Arc<Mutex<MonitorState>>, shaper: &Arc<Mutex<ShaperEngine>>) {
    let rule_keys: Vec<String> = match shaper.lock() {
        Ok(s) => {
            if s.enabled {
                s.rules.keys().cloned().collect()
            } else {
                Vec::new()
            }
        }
        Err(_) => return,
    };

    let (inputs, primary_if) = match monitor.lock() {
        Ok(mut m) => {
            let collected = if rule_keys.is_empty() {
                HashMap::new()
            } else {
                m.collect_shaper_inputs(&rule_keys)
            };
            (collected, m.primary_interface.clone())
        }
        Err(_) => return,
    };

    if let Ok(mut s) = shaper.lock() {
        s.sync_with_inputs(&inputs, &primary_if);
    }
}

pub fn main() {
    let mut socket_path = DEFAULT_SOCKET_PATH.to_string();
    let mut state_path_arg: Option<PathBuf> = None;
    let mut stats_db_arg: Option<PathBuf> = None;
    let mut no_pf = false;

    let mut args = env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--socket" => {
                if let Some(val) = args.next() {
                    socket_path = val;
                }
            }
            "--state" => {
                if let Some(val) = args.next() {
                    state_path_arg = Some(PathBuf::from(val));
                }
            }
            "--stats-db" => {
                if let Some(val) = args.next() {
                    stats_db_arg = Some(PathBuf::from(val));
                }
            }
            "--no-pf" => {
                no_pf = true;
            }
            "--help" | "-h" => {
                println!(
                    "nnshaperd {}\nUsage: nnshaperd [--socket <path>] [--state <path>] [--stats-db <path>] [--no-pf]",
                    env!("CARGO_PKG_VERSION")
                );
                return;
            }
            other => {
                eprintln!("Unknown argument: {other}");
                std::process::exit(2);
            }
        }
    }

    unsafe {
        signal(SIGINT, handle_signal);
        signal(SIGTERM, handle_signal);
    }

    let running = Arc::new(AtomicBool::new(true));
    let running_watcher = Arc::clone(&running);
    std::thread::spawn(move || {
        while RUNNING_FLAG.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        running_watcher.store(false, Ordering::Relaxed);
    });

    let state_path = if let Some(explicit) = state_path_arg {
        Some(explicit)
    } else if no_pf {
        None
    } else {
        Some(PathBuf::from(config::DEFAULT_STATE_PATH))
    };
    let state_store = Arc::new(config::StateStore::new(state_path));
    let stats_db_path = if let Some(explicit) = stats_db_arg {
        Some(explicit)
    } else if no_pf {
        None
    } else {
        Some(PathBuf::from(stats::DEFAULT_STATS_DB_PATH))
    };
    let stats_store = Arc::new(stats::StatsStore::open(stats_db_path));

    let monitor = Arc::new(Mutex::new(MonitorState::with_stats(Arc::clone(&stats_store))));
    let shaper = Arc::new(Mutex::new(ShaperEngine::new(no_pf)));
    let mut initial_watched: HashSet<String> = HashSet::new();
    if let Some(persisted) = state_store.load() {
        if let Ok(mut eng) = shaper.lock() {
            eng.apply_persisted_state(persisted);
            if eng.enabled {
                initial_watched = eng.rules.keys().cloned().collect();
            }
        }
    }

    let initial_pids = process::snapshot_running_app_pids();
    if let Ok(mut mon) = monitor.lock() {
        mon.update_running_pids(initial_pids);
        mon.set_watched_rules(initial_watched);
    }
    // Enforce any persisted rules immediately on startup before accepting clients.
    sync_shaper_once(&monitor, &shaper);

    let (shaper_tx, shaper_rx) = mpsc::channel::<ShaperSignal>();
    let mut ntstat_stream = monitor::start_ntstat_collector(Arc::clone(&monitor), shaper_tx);
    let ntstat_active = ntstat_stream.is_some();

    eprintln!(
        "nnshaperd starting (socket={}, shaper_available={}, collector={}, state={}, stats_db={})",
        socket_path,
        shaper.lock().map(|s| s.available).unwrap_or(false),
        if ntstat_active {
            "ntstat-event-driven"
        } else {
            "nettop-fallback"
        },
        state_store.path_display(),
        stats_store.path_display()
    );

    let nettop_pid = Arc::new(AtomicI32::new(0));
    // Pass only Weak refs to worker threads so `ntstat_stream.stop()` on shutdown is authoritative.
    let ntstat_weak = ntstat_stream.as_ref().map(Arc::downgrade);
    let if_handle = monitor::spawn_interface_sampler(
        Arc::clone(&monitor),
        Arc::clone(&stats_store),
        Arc::clone(&running),
        ntstat_weak.clone(),
    );
    let nettop_handle = if ntstat_active {
        None
    } else {
        Some(monitor::spawn_nettop_collector(
            Arc::clone(&monitor),
            Arc::clone(&running),
            Arc::clone(&nettop_pid),
        ))
    };

    let shaper_mon = Arc::clone(&monitor);
    let shaper_eng = Arc::clone(&shaper);
    let shaper_run = Arc::clone(&running);
    let idle_timeout = if ntstat_active {
        Duration::from_secs(2)
    } else {
        Duration::from_millis(250)
    };
    let shaper_ntstat = ntstat_weak;
    let shaper_handle = std::thread::spawn(move || {
        let mut tokens: u32 = SHAPER_BURST_TOKENS;
        let mut last_refill = Instant::now();
        let mut probing_unbound = false;

        while shaper_run.load(Ordering::Relaxed) {
            // While a watched app holds a freshly created socket with no local port yet
            // (socket() issued but connect()/bind() delayed), re-probe every 25ms for up to
            // UNBOUND_PROBE_WINDOW instead of waiting ~900ms for the next counts refresh.
            let timeout = if probing_unbound {
                UNBOUND_PROBE_INTERVAL
            } else {
                idle_timeout
            };
            let recv = shaper_rx.recv_timeout(timeout);
            if !shaper_run.load(Ordering::Relaxed) {
                break;
            }
            if probing_unbound && matches!(recv, Err(RecvTimeoutError::Timeout)) {
                if let Some(stream) = shaper_ntstat.as_ref().and_then(|w| w.upgrade()) {
                    stream.request_descriptions();
                }
                sync_shaper_once(&shaper_mon, &shaper_eng);
                probing_unbound = shaper_mon
                    .lock()
                    .map(|m| m.has_recent_unbound_ruled_flows())
                    .unwrap_or(false);
                continue;
            }

            match recv {
                Ok(_sig) => {
                    while shaper_rx.try_recv().is_ok() {}
                    if !shaper_run.load(Ordering::Relaxed) {
                        break;
                    }

                    let elapsed = last_refill.elapsed();
                    let gained = (elapsed.as_millis() / SHAPER_COOLDOWN.as_millis()) as u32;
                    if gained > 0 {
                        tokens = (tokens + gained).min(SHAPER_BURST_TOKENS);
                        last_refill = Instant::now();
                    }

                    if tokens > 0 {
                        tokens -= 1;
                    } else {
                        let wait = SHAPER_COOLDOWN.saturating_sub(last_refill.elapsed());
                        if !wait.is_zero() {
                            std::thread::sleep(wait);
                        }
                        while shaper_rx.try_recv().is_ok() {}
                        last_refill = Instant::now();
                    }

                    if !shaper_run.load(Ordering::Relaxed) {
                        break;
                    }
                    sync_shaper_once(&shaper_mon, &shaper_eng);
                    probing_unbound = ntstat_active
                        && shaper_mon
                            .lock()
                            .map(|m| m.has_recent_unbound_ruled_flows())
                            .unwrap_or(false);
                }
                Err(RecvTimeoutError::Timeout) => {
                    if !shaper_run.load(Ordering::Relaxed) {
                        break;
                    }
                    let has_active_rules = shaper_eng
                        .lock()
                        .map(|s| s.enabled && (!s.rules.is_empty() || s.has_global_rule()))
                        .unwrap_or(false);
                    if !ntstat_active || has_active_rules {
                        sync_shaper_once(&shaper_mon, &shaper_eng);
                    }
                }
                Err(RecvTimeoutError::Disconnected) => {
                    if !ntstat_active {
                        std::thread::sleep(idle_timeout);
                        if shaper_run.load(Ordering::Relaxed) {
                            sync_shaper_once(&shaper_mon, &shaper_eng);
                        }
                    } else {
                        break;
                    }
                }
            }
        }
    });

    if let Err(err) = server::run_unix_server(
        &socket_path,
        Arc::clone(&monitor),
        Arc::clone(&shaper),
        Arc::clone(&state_store),
        Arc::clone(&stats_store),
        Arc::clone(&running),
    ) {
        eprintln!("nnshaperd unix server error: {err}");
        running.store(false, Ordering::Relaxed);
        RUNNING_FLAG.store(false, Ordering::Relaxed);
    }

    // Ordered shutdown:
    // 1. Explicitly stop ntstat (drops handler + shaper_tx so the worker sees Disconnected);
    //    worker threads only hold Weak refs, so this is authoritative.
    running.store(false, Ordering::Relaxed);
    if let Some(stream) = ntstat_stream.take() {
        stream.stop();
        drop(stream);
    }

    // 2. Stop nettop fallback child (if any).
    let child_pid = nettop_pid.load(Ordering::Relaxed);
    if child_pid > 0 {
        unsafe {
            kill(child_pid, SIGTERM);
        }
    }

    // 3. Join every thread that can touch ShaperEngine before tearing down pf.
    let _ = shaper_handle.join();
    let _ = if_handle.join();
    if let Some(handle) = nettop_handle {
        let _ = handle.join();
    }
    stats_store.flush_now();

    // 4. Only now flush the pf anchor, delete pipes and release the pf token.
    if let Ok(mut eng) = shaper.lock() {
        eng.shutdown();
    }
    eprintln!("nnshaperd exited cleanly");
}
}
