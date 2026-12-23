use std::collections::{HashMap, HashSet};
use std::fs;
use std::io::{BufRead, BufReader, Write};
use std::os::unix::fs::PermissionsExt;
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::config::StateStore;
use crate::ffi;
use crate::monitor::MonitorState;
use crate::process;
use crate::protocol::{AppRule, Request, Response};
use crate::shaper::ShaperEngine;
use crate::stats::StatsStore;

pub fn run_unix_server(
    socket_path: &str,
    monitor: Arc<Mutex<MonitorState>>,
    shaper: Arc<Mutex<ShaperEngine>>,
    state_store: Arc<StateStore>,
    stats_store: Arc<StatsStore>,
    running: Arc<AtomicBool>,
) -> std::io::Result<()> {
    let path = Path::new(socket_path);
    if path.exists() {
        let _ = fs::remove_file(path);
    }

    let listener = UnixListener::bind(path)?;
    listener.set_nonblocking(true)?;

    if ffi::is_root() {
        let _ = ffi::chown_staff(socket_path);
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o660));
    } else {
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o666));
    }

    while running.load(Ordering::Relaxed) {
        match listener.accept() {
            Ok((stream, _)) => {
                let _ = stream.set_nonblocking(false);
                let mon = Arc::clone(&monitor);
                let shp = Arc::clone(&shaper);
                let store = Arc::clone(&state_store);
                let stats = Arc::clone(&stats_store);
                std::thread::spawn(move || {
                    handle_client(stream, mon, shp, store, stats);
                });
            }
            Err(err) if err.kind() == std::io::ErrorKind::WouldBlock => {
                std::thread::sleep(Duration::from_millis(40));
            }
            Err(_) => {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }

    let _ = fs::remove_file(path);
    Ok(())
}

fn handle_client(
    stream: UnixStream,
    monitor: Arc<Mutex<MonitorState>>,
    shaper: Arc<Mutex<ShaperEngine>>,
    state_store: Arc<StateStore>,
    stats_store: Arc<StatsStore>,
) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
    let Ok(writer_stream) = stream.try_clone() else {
        return;
    };
    let mut reader = BufReader::new(stream);
    let mut writer = writer_stream;
    let mut line = String::new();

    loop {
        line.clear();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let resp = match serde_json::from_str::<Request>(trimmed) {
                    Ok(req) => dispatch_request(req, &monitor, &shaper, &state_store, &stats_store),
                    Err(e) => Response::err(format!("invalid json: {e}")),
                };
                if let Ok(json) = serde_json::to_string(&resp) {
                    if writer.write_all(json.as_bytes()).is_err()
                        || writer.write_all(b"\n").is_err()
                        || writer.flush().is_err()
                    {
                        break;
                    }
                }
            }
        }
    }
}

fn apply_rule_mutation<F>(
    monitor: &Arc<Mutex<MonitorState>>,
    shaper: &Arc<Mutex<ShaperEngine>>,
    refresh_pids: bool,
    mutate: F,
) -> bool
where
    F: FnOnce(&mut ShaperEngine),
{
    let fresh_pids = if refresh_pids {
        Some(process::snapshot_running_app_pids())
    } else {
        None
    };

    let (watched_set, rule_keys) = {
        let Ok(mut shp) = shaper.lock() else {
            return false;
        };
        mutate(&mut shp);
        let keys: Vec<String> = shp.rules.keys().cloned().collect();
        let watched: HashSet<String> = if shp.enabled {
            keys.iter().cloned().collect()
        } else {
            HashSet::new()
        };
        (watched, keys)
    };

    let (inputs, primary_if) = {
        let Ok(mut mon) = monitor.lock() else {
            return false;
        };
        if let Some(pid_map) = fresh_pids {
            mon.update_running_pids(pid_map);
        }
        mon.set_watched_rules(watched_set);
        let collected = if rule_keys.is_empty() {
            HashMap::new()
        } else {
            mon.collect_shaper_inputs(&rule_keys)
        };
        (collected, mon.primary_interface.clone())
    };

    let Ok(mut shp) = shaper.lock() else {
        return false;
    };
    shp.sync_with_inputs(&inputs, &primary_if);
    true
}

fn dispatch_request(
    req: Request,
    monitor: &Arc<Mutex<MonitorState>>,
    shaper: &Arc<Mutex<ShaperEngine>>,
    state_store: &Arc<StateStore>,
    stats_store: &Arc<StatsStore>,
) -> Response {
    match req {
        Request::Ping => {
            let (available, enabled) = shaper
                .lock()
                .map(|s| (s.available, s.enabled))
                .unwrap_or((false, false));
            Response {
                ok: true,
                error: None,
                version: Some(env!("CARGO_PKG_VERSION").to_string()),
                shaper_available: Some(available),
                enabled: Some(enabled),
                snapshot: None,
                stats: None,
            }
        }
        Request::GetSnapshot => {
            let Ok(mon) = monitor.lock() else {
                return Response::err("monitor lock poisoned");
            };
            let Ok(shp) = shaper.lock() else {
                return Response::err("shaper lock poisoned");
            };
            let snap = mon.to_snapshot(&shp);
            Response {
                ok: true,
                error: None,
                version: None,
                shaper_available: None,
                enabled: None,
                snapshot: Some(snap),
                stats: None,
            }
        }
        Request::SetRule {
            app_id,
            download_limit_bps,
            upload_limit_bps,
            blocked,
        } => {
            if blocked && crate::shaper::is_self_app_id(&app_id) {
                return Response::err("Cannot block nnShaper itself");
            }
            let has_active_rule =
                blocked || download_limit_bps.is_some() || upload_limit_bps.is_some();
            let updated = apply_rule_mutation(monitor, shaper, has_active_rule, |s| {
                s.set_rule(AppRule {
                    app_id,
                    download_limit_bps,
                    upload_limit_bps,
                    blocked,
                });
            });

            if updated {
                state_store.persist_latest(shaper);
                Response::ok_simple()
            } else {
                Response::err("failed to update rule")
            }
        }
        Request::SetGlobalRule {
            download_limit_bps,
            upload_limit_bps,
        } => {
            let updated = apply_rule_mutation(monitor, shaper, false, |s| {
                s.set_global_rule(download_limit_bps, upload_limit_bps);
            });

            if updated {
                state_store.persist_latest(shaper);
                Response::ok_simple()
            } else {
                Response::err("failed to update global rule")
            }
        }
        Request::ResetAll => {
            let reset_ok = apply_rule_mutation(monitor, shaper, false, |s| {
                s.reset_all();
            });

            if reset_ok {
                state_store.persist_latest(shaper);
                Response::ok_simple()
            } else {
                Response::err("shaper lock poisoned")
            }
        }
        Request::SetEnabled { enabled } => {
            let enabled_ok = apply_rule_mutation(monitor, shaper, enabled, |s| {
                s.set_enabled(enabled);
            });

            if enabled_ok {
                state_store.persist_latest(shaper);
                Response::ok_simple()
            } else {
                Response::err("failed to update enabled state")
            }
        }
        Request::GetTrafficStats {
            range,
            app_key,
            top_n,
        } => match stats_store.query_stats(range, app_key.as_deref(), top_n) {
            Ok(stats) => Response::ok_stats(stats),
            Err(err) => Response::err(err),
        },
        Request::ClearTrafficHistory { app_key } => {
            match stats_store.clear_history(app_key.as_deref()) {
                Ok(()) => Response::ok_simple(),
                Err(err) => Response::err(err),
            }
        }
    }
}
