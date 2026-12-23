use std::ffi::c_void;
use std::io::{BufRead, BufReader, Read, Write};
use std::ptr::null_mut;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use windows::core::PCWSTR;
use windows::Win32::Foundation::{
    CloseHandle, LocalFree, ERROR_IO_PENDING, ERROR_PIPE_CONNECTED, HANDLE, HLOCAL,
    INVALID_HANDLE_VALUE, WAIT_OBJECT_0,
};
use windows::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows::Win32::Security::{PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES};
use windows::Win32::Storage::FileSystem::{
    FlushFileBuffers, ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_BYTE, PIPE_TYPE_BYTE,
    PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
use windows::Win32::System::IO::{GetOverlappedResult, OVERLAPPED};

use crate::config::StateStore;
use crate::monitor::MonitorState;
use crate::protocol::{AppRule, Request, Response};
use crate::shaper::ShaperEngine;
use crate::stats::StatsStore;

pub const DEFAULT_PIPE_NAME: &str = r"\\.\pipe\nnshaper";

/// Allow LocalSystem (SY), Built-in Admins (BA) full access, and Authenticated Users (AU)
/// read/write access so the unprivileged desktop GUI talks to the LocalSystem service cleanly.
const PIPE_SDDL: &str = "D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;AU)";
const IO_TIMEOUT_MS: u32 = 5000;

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

struct SecurityDescriptorGuard(PSECURITY_DESCRIPTOR);

impl Drop for SecurityDescriptorGuard {
    fn drop(&mut self) {
        if !self.0 .0.is_null() {
            unsafe {
                let _ = LocalFree(HLOCAL(self.0 .0));
            }
        }
    }
}

struct PipeStream {
    handle: HANDLE,
    event: HANDLE,
}

unsafe impl Send for PipeStream {}

impl PipeStream {
    fn new(handle: HANDLE) -> std::io::Result<Self> {
        let event = unsafe { CreateEventW(None, true, false, None) }
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;
        Ok(Self { handle, event })
    }
}

impl Read for PipeStream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        unsafe {
            let _ = ResetEvent(self.event);
            let mut ov = OVERLAPPED {
                hEvent: self.event,
                ..Default::default()
            };
            let mut read_bytes = 0u32;
            let res = ReadFile(self.handle, Some(buf), Some(&mut read_bytes), Some(&mut ov));
            match res {
                Ok(()) => Ok(read_bytes as usize),
                Err(e) if e.code().0 as u32 & 0xFFFF == ERROR_IO_PENDING.0 => {
                    let wait = WaitForSingleObject(self.event, IO_TIMEOUT_MS);
                    if wait != WAIT_OBJECT_0 {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            "pipe read timeout",
                        ));
                    }
                    let mut transferred = 0u32;
                    GetOverlappedResult(self.handle, &ov, &mut transferred, false)
                        .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?;
                    Ok(transferred as usize)
                }
                Err(e) => {
                    let code = (e.code().0 as u32) & 0xFFFF;
                    // ERROR_BROKEN_PIPE (109) / ERROR_NO_DATA (232) -> EOF
                    if code == 109 || code == 232 {
                        Ok(0)
                    } else {
                        Err(std::io::Error::from_raw_os_error(code as i32))
                    }
                }
            }
        }
    }
}

impl Write for PipeStream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        unsafe {
            let _ = ResetEvent(self.event);
            let mut ov = OVERLAPPED {
                hEvent: self.event,
                ..Default::default()
            };
            let mut written = 0u32;
            let res = WriteFile(self.handle, Some(buf), Some(&mut written), Some(&mut ov));
            match res {
                Ok(()) => Ok(written as usize),
                Err(e) if e.code().0 as u32 & 0xFFFF == ERROR_IO_PENDING.0 => {
                    let wait = WaitForSingleObject(self.event, IO_TIMEOUT_MS);
                    if wait != WAIT_OBJECT_0 {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            "pipe write timeout",
                        ));
                    }
                    let mut transferred = 0u32;
                    GetOverlappedResult(self.handle, &ov, &mut transferred, false)
                        .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?;
                    Ok(transferred as usize)
                }
                Err(e) => Err(std::io::Error::from_raw_os_error(
                    ((e.code().0 as u32) & 0xFFFF) as i32,
                )),
            }
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        unsafe {
            let _ = FlushFileBuffers(self.handle);
        }
        Ok(())
    }
}

impl Drop for PipeStream {
    fn drop(&mut self) {
        unsafe {
            let _ = FlushFileBuffers(self.handle);
            let _ = DisconnectNamedPipe(self.handle);
            let _ = CloseHandle(self.event);
            let _ = CloseHandle(self.handle);
        }
    }
}

pub fn run_pipe_server(
    pipe_name: &str,
    monitor: Arc<Mutex<MonitorState>>,
    shaper: Arc<Mutex<ShaperEngine>>,
    state_store: Arc<StateStore>,
    stats_store: Arc<StatsStore>,
    running: Arc<AtomicBool>,
) -> std::io::Result<()> {
    let pipe_w = to_wide_null(pipe_name);
    let sddl_w = to_wide_null(PIPE_SDDL);

    let mut sd = PSECURITY_DESCRIPTOR(null_mut());
    unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            PCWSTR(sddl_w.as_ptr()),
            SDDL_REVISION_1,
            &mut sd,
            None,
        )
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::PermissionDenied, e.to_string()))?;
    }
    let _sd_guard = SecurityDescriptorGuard(sd);

    let connect_event = unsafe { CreateEventW(None, true, false, None) }
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::Other, e.to_string()))?;

    let mut first_instance = true;
    while running.load(Ordering::Relaxed) {
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd.0,
            bInheritHandle: false.into(),
        };

        let open_mode = PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED;
        let pipe = unsafe {
            CreateNamedPipeW(
                PCWSTR(pipe_w.as_ptr()),
                open_mode,
                PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT,
                PIPE_UNLIMITED_INSTANCES,
                65_536,
                65_536,
                0,
                Some(&sa),
            )
        };
        if pipe == INVALID_HANDLE_VALUE {
            let err = std::io::Error::last_os_error();
            if first_instance {
                unsafe { let _ = CloseHandle(connect_event); };
                return Err(err);
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
            continue;
        }
        first_instance = false;

        unsafe {
            let _ = ResetEvent(connect_event);
        }
        let mut ov = OVERLAPPED {
            hEvent: connect_event,
            ..Default::default()
        };
        let connected = unsafe { ConnectNamedPipe(pipe, Some(&mut ov)) };
        let ready = match connected {
            Ok(()) => true,
            Err(e) => {
                let code = (e.code().0 as u32) & 0xFFFF;
                if code == ERROR_PIPE_CONNECTED.0 {
                    true
                } else if code == ERROR_IO_PENDING.0 {
                    let mut accepted = false;
                    while running.load(Ordering::Relaxed) {
                        let wait = unsafe { WaitForSingleObject(connect_event, 100) };
                        if wait == WAIT_OBJECT_0 {
                            let mut dummy = 0u32;
                            let gr = unsafe { GetOverlappedResult(pipe, &ov, &mut dummy, false) };
                            accepted = gr.is_ok();
                            break;
                        }
                    }
                    accepted
                } else {
                    false
                }
            }
        };

        if !ready || !running.load(Ordering::Relaxed) {
            unsafe {
                let _ = CloseHandle(pipe);
            }
            continue;
        }

        let mon = Arc::clone(&monitor);
        let shp = Arc::clone(&shaper);
        let store = Arc::clone(&state_store);
        let stats = Arc::clone(&stats_store);
        let pipe_raw = pipe.0 as usize;
        std::thread::spawn(move || {
            let h = HANDLE(pipe_raw as *mut c_void);
            if let Ok(stream) = PipeStream::new(h) {
                handle_client(stream, mon, shp, store, stats);
            } else {
                unsafe {
                    let _ = CloseHandle(h);
                }
            }
        });
    }

    unsafe {
        let _ = CloseHandle(connect_event);
    }
    Ok(())
}

fn handle_client(
    stream: PipeStream,
    monitor: Arc<Mutex<MonitorState>>,
    shaper: Arc<Mutex<ShaperEngine>>,
    state_store: Arc<StateStore>,
    stats_store: Arc<StatsStore>,
) {
    let handle = stream.handle;
    let Ok(writer_event) = (unsafe { CreateEventW(None, true, false, None) }) else {
        return;
    };
    let mut writer_ov_handle = writer_event;
    let mut reader = BufReader::new(stream);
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
                if let Ok(mut json) = serde_json::to_string(&resp) {
                    json.push('\n');
                    if write_all_overlapped(handle, &mut writer_ov_handle, json.as_bytes()).is_err()
                    {
                        break;
                    }
                }
            }
        }
    }

    unsafe {
        let _ = CloseHandle(writer_ov_handle);
    }
}

fn write_all_overlapped(handle: HANDLE, event: &mut HANDLE, mut data: &[u8]) -> std::io::Result<()> {
    while !data.is_empty() {
        unsafe {
            let _ = ResetEvent(*event);
            let mut ov = OVERLAPPED {
                hEvent: *event,
                ..Default::default()
            };
            let mut written = 0u32;
            let res = WriteFile(handle, Some(data), Some(&mut written), Some(&mut ov));
            let n = match res {
                Ok(()) => written as usize,
                Err(e) if (e.code().0 as u32) & 0xFFFF == ERROR_IO_PENDING.0 => {
                    let wait = WaitForSingleObject(*event, IO_TIMEOUT_MS);
                    if wait != WAIT_OBJECT_0 {
                        return Err(std::io::Error::new(
                            std::io::ErrorKind::TimedOut,
                            "pipe write timeout",
                        ));
                    }
                    let mut transferred = 0u32;
                    GetOverlappedResult(handle, &ov, &mut transferred, false)
                        .map_err(|e| std::io::Error::from_raw_os_error(e.code().0))?;
                    transferred as usize
                }
                Err(e) => {
                    return Err(std::io::Error::from_raw_os_error(
                        ((e.code().0 as u32) & 0xFFFF) as i32,
                    ));
                }
            };
            if n == 0 {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::WriteZero,
                    "pipe wrote 0 bytes",
                ));
            }
            data = &data[n..];
        }
    }
    Ok(())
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
            let updated = {
                let Ok(mut shp) = shaper.lock() else {
                    return Response::err("shaper lock poisoned");
                };
                shp.set_rule(AppRule {
                    app_id,
                    download_limit_bps,
                    upload_limit_bps,
                    blocked,
                });
                true
            };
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
            {
                let Ok(mut shp) = shaper.lock() else {
                    return Response::err("shaper lock poisoned");
                };
                shp.set_global_rule(download_limit_bps, upload_limit_bps);
            }
            state_store.persist_latest(shaper);
            Response::ok_simple()
        }
        Request::ResetAll => {
            {
                let Ok(mut shp) = shaper.lock() else {
                    return Response::err("shaper lock poisoned");
                };
                shp.reset_all();
            }
            state_store.persist_latest(shaper);
            Response::ok_simple()
        }
        Request::SetEnabled { enabled } => {
            {
                let Ok(mut shp) = shaper.lock() else {
                    return Response::err("shaper lock poisoned");
                };
                shp.set_enabled(enabled);
            }
            state_store.persist_latest(shaper);
            Response::ok_simple()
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
