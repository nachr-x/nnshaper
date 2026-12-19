mod config;
mod ffi;
mod monitor;
mod process;
mod protocol;
mod server;
mod shaper;

use std::env;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use monitor::MonitorState;
use shaper::ShaperEngine;

const DEFAULT_SOCKET_PATH: &str = "/var/run/nnshaper.sock";
const SIGINT: i32 = 2;
const SIGTERM: i32 = 15;

static RUNNING_FLAG: AtomicBool = AtomicBool::new(true);

extern "C" fn handle_signal(_sig: i32) {
    RUNNING_FLAG.store(false, Ordering::Relaxed);
}

extern "C" {
    fn signal(sig: i32, handler: extern "C" fn(i32)) -> usize;
    fn kill(pid: i32, sig: i32) -> i32;
}

fn main() {
    let mut socket_path = DEFAULT_SOCKET_PATH.to_string();
    let mut state_path_arg: Option<PathBuf> = None;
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
            "--no-pf" => {
                no_pf = true;
            }
            "--help" | "-h" => {
                println!(
                    "nnshaperd {}\nUsage: nnshaperd [--socket <path>] [--state <path>] [--no-pf]",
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

    let monitor = Arc::new(Mutex::new(MonitorState::new()));
    let shaper = Arc::new(Mutex::new(ShaperEngine::new(no_pf)));
    if let Some(persisted) = state_store.load() {
        if let Ok(mut eng) = shaper.lock() {
            eng.apply_persisted_state(persisted);
        }
    }
    let initial_pids = process::snapshot_running_app_pids();
    if let Ok(mut mon) = monitor.lock() {
        mon.update_running_pids(initial_pids);
    }

    eprintln!(
        "nnshaperd starting (socket={}, shaper_available={}, state={})",
        socket_path,
        shaper.lock().map(|s| s.available).unwrap_or(false),
        state_store.path_display()
    );

    let nettop_pid = Arc::new(AtomicI32::new(0));
    let if_handle = monitor::spawn_interface_sampler(Arc::clone(&monitor), Arc::clone(&running));
    let nettop_handle = monitor::spawn_nettop_collector(
        Arc::clone(&monitor),
        Arc::clone(&running),
        Arc::clone(&nettop_pid),
    );

    let shaper_mon = Arc::clone(&monitor);
    let shaper_eng = Arc::clone(&shaper);
    let shaper_run = Arc::clone(&running);
    let shaper_handle = std::thread::spawn(move || {
        while shaper_run.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(250));
            if !shaper_run.load(Ordering::Relaxed) {
                break;
            }
            let pids_opt = shaper_mon
                .lock()
                .ok()
                .and_then(|m| shaper_eng.lock().ok().map(|s| (m.pids_for_rules(&s), s)));
            if let Some((pids, mut eng)) = pids_opt {
                eng.sync(&pids);
            }
        }
    });

    if let Err(err) = server::run_unix_server(
        &socket_path,
        Arc::clone(&monitor),
        Arc::clone(&shaper),
        Arc::clone(&state_store),
        Arc::clone(&running),
    ) {
        eprintln!("nnshaperd unix server error: {err}");
        running.store(false, Ordering::Relaxed);
        RUNNING_FLAG.store(false, Ordering::Relaxed);
    }

    if let Ok(mut eng) = shaper.lock() {
        eng.shutdown();
    }

    let child_pid = nettop_pid.load(Ordering::Relaxed);
    if child_pid > 0 {
        unsafe {
            kill(child_pid, SIGTERM);
        }
    }

    let _ = shaper_handle.join();
    let _ = if_handle.join();
    let _ = nettop_handle.join();
    eprintln!("nnshaperd exited cleanly");
}
