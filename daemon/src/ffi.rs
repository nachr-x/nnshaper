use std::ffi::CString;
use std::os::raw::c_char;

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PortEntry {
    pub local_port: u16,
    pub remote_port: u16,
    pub proto: u8,
    pub is_ipv6: u8,
}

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
