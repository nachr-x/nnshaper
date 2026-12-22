use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use windows::Win32::Foundation::BOOL;
use windows::Win32::System::Console::{
    SetConsoleCtrlHandler, CTRL_BREAK_EVENT, CTRL_CLOSE_EVENT, CTRL_C_EVENT, CTRL_SHUTDOWN_EVENT,
};
use windows_service::service::{
    ServiceAccess, ServiceControl, ServiceControlAccept, ServiceErrorControl, ServiceExitCode,
    ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
};
use windows_service::service_control_handler::{self, ServiceControlHandlerResult};
use windows_service::service_manager::{ServiceManager, ServiceManagerAccess};
use windows_service::{define_windows_service, service_dispatcher};

use crate::config;
use crate::monitor::{self, MonitorState};
use crate::server::{self, DEFAULT_PIPE_NAME};
use crate::shaper::ShaperEngine;

const SERVICE_NAME: &str = "nnshaperd";
const SERVICE_DISPLAY_NAME: &str = "nnShaper Network Shaper Daemon";
const SERVICE_DESCRIPTION: &str =
    "Privileged background service for nnShaper per-app bandwidth monitoring, throttling, and blocking.";
const SERVICE_BIN_DIR: &str = r"C:\ProgramData\nnShaper\bin";
const SERVICE_FILES: &[&str] = &["nnshaperd.exe", "WinDivert.dll", "WinDivert64.sys"];
const ERROR_FAILED_SERVICE_CONTROLLER_CONNECT: i32 = 1063;

static CONSOLE_RUNNING: AtomicBool = AtomicBool::new(true);

unsafe extern "system" fn console_ctrl_handler(ctrl_type: u32) -> BOOL {
    if matches!(
        ctrl_type,
        CTRL_C_EVENT | CTRL_BREAK_EVENT | CTRL_CLOSE_EVENT | CTRL_SHUTDOWN_EVENT
    ) {
        CONSOLE_RUNNING.store(false, Ordering::SeqCst);
        BOOL(1)
    } else {
        BOOL(0)
    }
}

#[derive(Clone)]
struct DaemonConfig {
    pipe_name: String,
    state_path: Option<PathBuf>,
    no_shaper: bool,
}

fn parse_daemon_config(args: &[String]) -> (DaemonConfig, &'static str) {
    let mut mode = "auto";
    let mut pipe_name = DEFAULT_PIPE_NAME.to_string();
    let mut state_path_arg: Option<PathBuf> = None;
    let mut no_shaper = false;

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--console" => mode = "console",
            "--service" => mode = "service",
            "--install-service" => mode = "install",
            "--uninstall-service" => mode = "uninstall",
            "--pipe" | "--socket" => {
                if let Some(v) = args.get(i + 1) {
                    pipe_name = v.clone();
                    i += 1;
                }
            }
            "--state" => {
                if let Some(v) = args.get(i + 1) {
                    state_path_arg = Some(PathBuf::from(v));
                    i += 1;
                }
            }
            "--no-shaper" | "--no-pf" => no_shaper = true,
            "--help" | "-h" => {
                println!(
                    "nnshaperd {}\nUsage: nnshaperd [--console | --service | --install-service | --uninstall-service] [--pipe <name>] [--state <path>] [--no-shaper]",
                    env!("CARGO_PKG_VERSION")
                );
                std::process::exit(0);
            }
            other => {
                eprintln!("Unknown argument: {other}");
                std::process::exit(2);
            }
        }
        i += 1;
    }

    let state_path = if let Some(explicit) = state_path_arg {
        Some(explicit)
    } else if no_shaper {
        None
    } else {
        Some(PathBuf::from(config::DEFAULT_STATE_PATH))
    };

    (
        DaemonConfig {
            pipe_name,
            state_path,
            no_shaper,
        },
        mode,
    )
}

fn run_daemon_core(cfg: DaemonConfig, running: Arc<AtomicBool>) {
    let state_store = Arc::new(config::StateStore::new(cfg.state_path));
    let monitor = Arc::new(Mutex::new(MonitorState::new()));
    let shaper = Arc::new(Mutex::new(ShaperEngine::new(cfg.no_shaper)));

    if let Some(persisted) = state_store.load() {
        if let Ok(mut eng) = shaper.lock() {
            eng.apply_persisted_state(persisted);
        }
    }

    let mut etw_guard = monitor::start_etw_collector();
    let etw_name = monitor::etw_session_name_if_active(&etw_guard);

    eprintln!(
        "nnshaperd starting (pipe={}, shaper_available={}, etw={}, state={})",
        cfg.pipe_name,
        shaper.lock().map(|s| s.available).unwrap_or(false),
        etw_name.is_some(),
        state_store.path_display()
    );

    let sampler = monitor::spawn_interface_sampler(
        Arc::clone(&monitor),
        Arc::clone(&shaper),
        Arc::clone(&running),
        etw_name,
    );

    if let Err(err) = server::run_pipe_server(
        &cfg.pipe_name,
        Arc::clone(&monitor),
        Arc::clone(&shaper),
        Arc::clone(&state_store),
        Arc::clone(&running),
    ) {
        eprintln!("nnshaperd pipe server error: {err}");
        running.store(false, Ordering::Relaxed);
    }

    running.store(false, Ordering::Relaxed);
    let _ = sampler.join();
    if let Some(mut g) = etw_guard.take() {
        g.stop();
    }
    if let Ok(mut eng) = shaper.lock() {
        eng.shutdown();
    }
    eprintln!("nnshaperd exited cleanly");
}

define_windows_service!(ffi_service_main, windows_service_main);

fn windows_service_main(_arguments: Vec<OsString>) {
    let args: Vec<String> = env::args().skip(1).collect();
    let (cfg, _) = parse_daemon_config(&args);
    let running = Arc::new(AtomicBool::new(true));
    let running_ctrl = Arc::clone(&running);

    let status_handle = match service_control_handler::register(
        SERVICE_NAME,
        move |control_event| match control_event {
            ServiceControl::Stop | ServiceControl::Shutdown => {
                running_ctrl.store(false, Ordering::SeqCst);
                ServiceControlHandlerResult::NoError
            }
            ServiceControl::Interrogate => ServiceControlHandlerResult::NoError,
            _ => ServiceControlHandlerResult::NotImplemented,
        },
    ) {
        Ok(h) => h,
        Err(e) => {
            eprintln!("nnshaperd service register failed: {e}");
            return;
        }
    };

    let _ = status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::Running,
        controls_accepted: ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN,
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    });

    run_daemon_core(cfg, running);

    let _ = status_handle.set_service_status(ServiceStatus {
        service_type: ServiceType::OWN_PROCESS,
        current_state: ServiceState::Stopped,
        controls_accepted: ServiceControlAccept::empty(),
        exit_code: ServiceExitCode::Win32(0),
        checkpoint: 0,
        wait_hint: Duration::default(),
        process_id: None,
    });
}

fn is_same_dir_ci(a: &Path, b: &Path) -> bool {
    a.to_string_lossy()
        .trim_end_matches(['\\', '/'])
        .eq_ignore_ascii_case(b.to_string_lossy().trim_end_matches(['\\', '/']))
}

fn wait_for_service_stopped(service: &windows_service::service::Service) {
    if let Ok(st) = service.query_status() {
        if st.current_state == ServiceState::Stopped {
            return;
        }
        if st.current_state != ServiceState::StopPending {
            let _ = service.stop();
        }
    }
    for _ in 0..40 {
        match service.query_status() {
            Ok(st) if st.current_state == ServiceState::Stopped => break,
            _ => std::thread::sleep(Duration::from_millis(150)),
        }
    }
    // Brief grace period so WinDivert64.sys / DLL handles are fully released.
    std::thread::sleep(Duration::from_millis(200));
}

fn install_service(cfg: &DaemonConfig) -> Result<(), String> {
    let exe_path = env::current_exe().map_err(|e| format!("current_exe failed: {e}"))?;
    let src_dir = exe_path
        .parent()
        .ok_or_else(|| "current_exe has no parent directory".to_string())?;
    let bin_dir = PathBuf::from(SERVICE_BIN_DIR);
    let target_exe = bin_dir.join("nnshaperd.exe");

    let mut launch_args = vec![OsString::from("--service")];
    if cfg.pipe_name != DEFAULT_PIPE_NAME {
        launch_args.push(OsString::from("--pipe"));
        launch_args.push(OsString::from(&cfg.pipe_name));
    }
    if let Some(ref sp) = cfg.state_path {
        if sp != &PathBuf::from(config::DEFAULT_STATE_PATH) {
            launch_args.push(OsString::from("--state"));
            launch_args.push(sp.as_os_str().to_os_string());
        }
    }
    if cfg.no_shaper {
        launch_args.push(OsString::from("--no-shaper"));
    }

    let manager = ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | ServiceManagerAccess::CREATE_SERVICE,
    )
    .map_err(|e| format!("open SCM failed: {e}"))?;

    // If an older service instance is running, stop it first so binaries can be replaced cleanly.
    let existing = manager
        .open_service(
            SERVICE_NAME,
            ServiceAccess::CHANGE_CONFIG
                | ServiceAccess::START
                | ServiceAccess::QUERY_STATUS
                | ServiceAccess::STOP,
        )
        .ok();
    if let Some(ref svc) = existing {
        wait_for_service_stopped(svc);
    }

    // Stage daemon + WinDivert into C:\ProgramData\nnShaper\bin so user app upgrades never hit file locks.
    if !is_same_dir_ci(src_dir, &bin_dir) {
        fs::create_dir_all(&bin_dir)
            .map_err(|e| format!("create_dir_all({}) failed: {e}", bin_dir.display()))?;
        for name in SERVICE_FILES {
            let src = src_dir.join(name);
            let dst = bin_dir.join(name);
            fs::copy(&src, &dst).map_err(|e| {
                format!("copy {} -> {} failed: {e}", src.display(), dst.display())
            })?;
        }
    }

    let info = ServiceInfo {
        name: OsString::from(SERVICE_NAME),
        display_name: OsString::from(SERVICE_DISPLAY_NAME),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: target_exe,
        launch_arguments: launch_args,
        dependencies: vec![],
        account_name: None, // LocalSystem
        account_password: None,
    };

    let service = match existing {
        Some(svc) => {
            svc.change_config(&info)
                .map_err(|e| format!("change_config failed: {e}"))?;
            svc
        }
        None => manager
            .create_service(
                &info,
                ServiceAccess::CHANGE_CONFIG | ServiceAccess::START | ServiceAccess::QUERY_STATUS,
            )
            .map_err(|e| format!("create_service failed: {e}"))?,
    };
    let _ = service.set_description(SERVICE_DESCRIPTION);

    let status = service
        .query_status()
        .map_err(|e| format!("query_status failed: {e}"))?;
    if status.current_state == ServiceState::Stopped {
        service
            .start(&[] as &[&str])
            .map_err(|e| format!("service start failed: {e}"))?;
    }
    println!(
        "Service '{SERVICE_NAME}' installed to {} and started.",
        bin_dir.display()
    );
    Ok(())
}

fn uninstall_service() -> Result<(), String> {
    let manager = ServiceManager::local_computer(None::<&str>, ServiceManagerAccess::CONNECT)
        .map_err(|e| format!("open SCM failed: {e}"))?;
    let service = match manager.open_service(
        SERVICE_NAME,
        ServiceAccess::STOP | ServiceAccess::DELETE | ServiceAccess::QUERY_STATUS,
    ) {
        Ok(s) => s,
        Err(e) => return Err(format!("open_service('{SERVICE_NAME}') failed: {e}")),
    };

    wait_for_service_stopped(&service);
    service
        .delete()
        .map_err(|e| format!("service delete failed: {e}"))?;

    // Best-effort cleanup of staged binaries in C:\ProgramData\nnShaper\bin.
    let bin_dir = PathBuf::from(SERVICE_BIN_DIR);
    let current = env::current_exe().ok();
    for name in SERVICE_FILES {
        let p = bin_dir.join(name);
        let is_self = current
            .as_ref()
            .map(|c| {
                c.to_string_lossy()
                    .eq_ignore_ascii_case(&p.to_string_lossy())
            })
            .unwrap_or(false);
        if !is_self && p.exists() {
            let _ = fs::remove_file(&p);
        }
    }

    println!("Service '{SERVICE_NAME}' stopped and removed.");
    Ok(())
}

pub fn windows_entry() {
    let args: Vec<String> = env::args().skip(1).collect();
    let (cfg, mode) = parse_daemon_config(&args);

    match mode {
        "install" => {
            if let Err(e) = install_service(&cfg) {
                eprintln!("ERROR: {e}");
                std::process::exit(1);
            }
        }
        "uninstall" => {
            if let Err(e) = uninstall_service() {
                eprintln!("ERROR: {e}");
                std::process::exit(1);
            }
        }
        "service" => {
            if let Err(e) = service_dispatcher::start(SERVICE_NAME, ffi_service_main) {
                eprintln!("ERROR: service_dispatcher::start failed: {e}");
                std::process::exit(1);
            }
        }
        "console" => run_console(cfg),
        _ => {
            // Auto mode: attempt SCM launch; fall back to interactive console when run directly.
            match service_dispatcher::start(SERVICE_NAME, ffi_service_main) {
                Ok(()) => {}
                Err(windows_service::Error::Winapi(ref io_err))
                    if io_err.raw_os_error() == Some(ERROR_FAILED_SERVICE_CONTROLLER_CONNECT) =>
                {
                    run_console(cfg);
                }
                Err(e) => {
                    eprintln!("ERROR: service_dispatcher::start failed: {e}");
                    std::process::exit(1);
                }
            }
        }
    }
}

fn run_console(cfg: DaemonConfig) {
    unsafe {
        let _ = SetConsoleCtrlHandler(Some(console_ctrl_handler), true);
    }
    let running = Arc::new(AtomicBool::new(true));
    let running_watcher = Arc::clone(&running);
    std::thread::spawn(move || {
        while CONSOLE_RUNNING.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(50));
        }
        running_watcher.store(false, Ordering::Relaxed);
    });
    run_daemon_core(cfg, running);
}
