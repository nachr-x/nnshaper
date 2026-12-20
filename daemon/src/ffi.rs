use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_void};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Mutex;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortEntry {
    pub local_port: u16,
    pub remote_port: u16,
    pub proto: u8,
    pub is_ipv6: u8,
}

type NtstatDescCb = unsafe extern "C" fn(
    ctx: *mut c_void,
    flow_id: u64,
    pid: i32,
    epid: i32,
    proto: u8,
    local_port: u16,
    is_inactive: u8,
    proc_name: *const c_char,
);
type NtstatCountsCb = unsafe extern "C" fn(ctx: *mut c_void, flow_id: u64, rx_bytes: u64, tx_bytes: u64);
type NtstatRemovedCb = unsafe extern "C" fn(ctx: *mut c_void, flow_id: u64);
type NtstatReadyCb = unsafe extern "C" fn(ctx: *mut c_void);
type NtstatFreeCtxCb = unsafe extern "C" fn(ctx: *mut c_void);

extern "C" {
    fn nn_list_pids(out_pids: *mut i32, max_pids: i32) -> i32;
    fn nn_pid_path(pid: i32, buf: *mut c_char, buf_len: u32) -> i32;
    fn nn_pid_inet_ports(pid: i32, out_entries: *mut PortEntry, max_entries: i32) -> i32;
    fn nn_global_if_bytes(
        out_rx: *mut u64,
        out_tx: *mut u64,
        out_primary_if: *mut c_char,
        if_buf_len: u32,
    ) -> i32;
    fn nn_is_root() -> i32;
    fn nn_chown_staff(path: *const c_char) -> i32;
    fn nn_open_pty(out_master: *mut i32, out_slave: *mut i32) -> i32;
    fn nn_poll_read(fd: i32, timeout_ms: i32) -> i32;

    fn nn_ntstat_start(
        ctx: *mut c_void,
        on_desc: NtstatDescCb,
        on_counts: NtstatCountsCb,
        on_removed: NtstatRemovedCb,
        on_ready: NtstatReadyCb,
        on_free_ctx: NtstatFreeCtxCb,
    ) -> *mut c_void;
    fn nn_ntstat_request_update(stream: *mut c_void);
    fn nn_ntstat_request_descriptions(stream: *mut c_void);
    fn nn_ntstat_stop(stream: *mut c_void);
}

pub fn list_pids() -> Vec<i32> {
    let mut buf = vec![0i32; 4096];
    let count = unsafe { nn_list_pids(buf.as_mut_ptr(), buf.len() as i32) };
    if count <= 0 {
        return Vec::new();
    }
    buf.truncate((count as usize).min(buf.len()));
    buf
}

pub fn pid_path(pid: i32) -> Option<String> {
    if pid <= 0 {
        return None;
    }
    let mut buf = vec![0u8; 4096];
    let len = unsafe { nn_pid_path(pid, buf.as_mut_ptr() as *mut c_char, buf.len() as u32) };
    if len <= 0 {
        return None;
    }
    let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    String::from_utf8(buf[..end].to_vec()).ok()
}

pub fn pid_inet_ports(pid: i32) -> Vec<PortEntry> {
    if pid <= 0 {
        return Vec::new();
    }
    let mut buf = vec![
        PortEntry {
            local_port: 0,
            remote_port: 0,
            proto: 0,
            is_ipv6: 0,
        };
        1024
    ];
    let count = unsafe { nn_pid_inet_ports(pid, buf.as_mut_ptr(), buf.len() as i32) };
    if count <= 0 {
        return Vec::new();
    }
    buf.truncate((count as usize).min(buf.len()));
    buf
}

pub fn global_if_bytes() -> Option<(u64, u64, String)> {
    let mut rx: u64 = 0;
    let mut tx: u64 = 0;
    let mut if_buf = vec![0u8; 64];
    let rc = unsafe {
        nn_global_if_bytes(
            &mut rx,
            &mut tx,
            if_buf.as_mut_ptr() as *mut c_char,
            if_buf.len() as u32,
        )
    };
    if rc != 0 {
        return None;
    }
    let end = if_buf.iter().position(|&b| b == 0).unwrap_or(if_buf.len());
    let primary_if = String::from_utf8_lossy(&if_buf[..end]).into_owned();
    Some((rx, tx, primary_if))
}

pub fn is_root() -> bool {
    unsafe { nn_is_root() == 1 }
}

pub fn chown_staff(path: &str) -> bool {
    let Ok(c_path) = CString::new(path) else {
        return false;
    };
    unsafe { nn_chown_staff(c_path.as_ptr()) == 0 }
}

pub fn open_pty() -> Option<(i32, i32)> {
    let mut master: i32 = -1;
    let mut slave: i32 = -1;
    let rc = unsafe { nn_open_pty(&mut master, &mut slave) };
    if rc == 0 && master >= 0 && slave >= 0 {
        Some((master, slave))
    } else {
        None
    }
}

pub fn poll_read(fd: i32, timeout_ms: i32) -> i32 {
    unsafe { nn_poll_read(fd, timeout_ms) }
}

#[derive(Debug, Clone, Copy)]
pub struct NtstatFlowDesc<'a> {
    pub flow_id: u64,
    pub pid: i32,
    pub epid: i32,
    pub proto: u8,
    pub local_port: u16,
    pub is_inactive: bool,
    pub proc_name: &'a str,
}

pub trait NtstatHandler: Send + 'static {
    fn on_desc(&mut self, desc: NtstatFlowDesc<'_>);
    fn on_counts(&mut self, flow_id: u64, rx_bytes: u64, tx_bytes: u64);
    fn on_removed(&mut self, flow_id: u64);
    fn on_ready(&mut self);
}

struct NtstatBox {
    inner: Mutex<Option<Box<dyn NtstatHandler>>>,
}

unsafe extern "C" fn trampoline_desc(
    ctx: *mut c_void,
    flow_id: u64,
    pid: i32,
    epid: i32,
    proto: u8,
    local_port: u16,
    is_inactive: u8,
    proc_name: *const c_char,
) {
    if ctx.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let name = if proc_name.is_null() {
            ""
        } else {
            unsafe { CStr::from_ptr(proc_name) }
                .to_str()
                .unwrap_or("")
        };
        let wrapper = unsafe { &*(ctx as *const NtstatBox) };
        if let Ok(mut guard) = wrapper.inner.lock() {
            if let Some(handler) = guard.as_mut() {
                handler.on_desc(NtstatFlowDesc {
                    flow_id,
                    pid,
                    epid,
                    proto,
                    local_port,
                    is_inactive: is_inactive != 0,
                    proc_name: name,
                });
            }
        }
    }));
}

unsafe extern "C" fn trampoline_counts(ctx: *mut c_void, flow_id: u64, rx_bytes: u64, tx_bytes: u64) {
    if ctx.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let wrapper = unsafe { &*(ctx as *const NtstatBox) };
        if let Ok(mut guard) = wrapper.inner.lock() {
            if let Some(handler) = guard.as_mut() {
                handler.on_counts(flow_id, rx_bytes, tx_bytes);
            }
        }
    }));
}

unsafe extern "C" fn trampoline_removed(ctx: *mut c_void, flow_id: u64) {
    if ctx.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let wrapper = unsafe { &*(ctx as *const NtstatBox) };
        if let Ok(mut guard) = wrapper.inner.lock() {
            if let Some(handler) = guard.as_mut() {
                handler.on_removed(flow_id);
            }
        }
    }));
}

unsafe extern "C" fn trampoline_ready(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        let wrapper = unsafe { &*(ctx as *const NtstatBox) };
        if let Ok(mut guard) = wrapper.inner.lock() {
            if let Some(handler) = guard.as_mut() {
                handler.on_ready();
            }
        }
    }));
}

unsafe extern "C" fn trampoline_free_ctx(ctx: *mut c_void) {
    if ctx.is_null() {
        return;
    }
    let _ = catch_unwind(AssertUnwindSafe(|| {
        unsafe {
            drop(Box::from_raw(ctx as *mut NtstatBox));
        }
    }));
}

struct StreamPtrs {
    raw: *mut c_void,
    ctx: *mut NtstatBox,
}

pub struct NtstatStream {
    state: Mutex<StreamPtrs>,
}

unsafe impl Send for NtstatStream {}
unsafe impl Sync for NtstatStream {}

impl NtstatStream {
    pub fn start<H: NtstatHandler>(handler: H) -> Option<Self> {
        let boxed = Box::new(NtstatBox {
            inner: Mutex::new(Some(Box::new(handler))),
        });
        let ctx_ptr = Box::into_raw(boxed);
        let raw = unsafe {
            nn_ntstat_start(
                ctx_ptr as *mut c_void,
                trampoline_desc,
                trampoline_counts,
                trampoline_removed,
                trampoline_ready,
                trampoline_free_ctx,
            )
        };
        if raw.is_null() {
            unsafe {
                drop(Box::from_raw(ctx_ptr));
            }
            None
        } else {
            Some(Self {
                state: Mutex::new(StreamPtrs { raw, ctx: ctx_ptr }),
            })
        }
    }

    pub fn request_update(&self) {
        if let Ok(guard) = self.state.lock() {
            if !guard.raw.is_null() {
                unsafe {
                    nn_ntstat_request_update(guard.raw);
                }
            }
        }
    }

    pub fn request_descriptions(&self) {
        if let Ok(guard) = self.state.lock() {
            if !guard.raw.is_null() {
                unsafe {
                    nn_ntstat_request_descriptions(guard.raw);
                }
            }
        }
    }

    /// Explicitly stops the underlying `NStatManager` and drops the Rust handler (closing any
    /// MPSC senders immediately), while letting GCD's queue finalizer reclaim the `NtstatBox`
    /// shell only after all asynchronous dispatch_source cancel blocks have completely drained.
    pub fn stop(&self) {
        let (raw, ctx) = match self.state.lock() {
            Ok(mut guard) => (
                std::mem::replace(&mut guard.raw, std::ptr::null_mut()),
                std::mem::replace(&mut guard.ctx, std::ptr::null_mut()),
            ),
            Err(_) => return,
        };
        if raw.is_null() {
            return;
        }
        if !ctx.is_null() {
            if let Ok(mut inner_guard) = unsafe { (*ctx).inner.lock() } {
                let _ = inner_guard.take();
            }
        }
        unsafe {
            nn_ntstat_stop(raw);
        }
    }
}

impl Drop for NtstatStream {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::global_if_bytes;

    #[test]
    fn global_if_bytes_reads_64bit_counters() {
        let first = global_if_bytes().expect("first global_if_bytes call should succeed");
        let second = global_if_bytes().expect("second global_if_bytes call should succeed");
        assert!(!first.2.is_empty());
        assert!(!second.2.is_empty());
        assert!(second.0 >= first.0);
        assert!(second.1 >= first.1);
        println!(
            "64-bit global_if_bytes: rx={} tx={} primary_if={}",
            second.0, second.1, second.2
        );
    }
}
