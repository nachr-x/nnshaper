use std::collections::HashMap;
use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::{Mutex, OnceLock};

#[cfg(target_os = "windows")]
use windows::core::PWSTR;
#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, ERROR_SUCCESS, INVALID_HANDLE_VALUE};
#[cfg(target_os = "windows")]
use windows::Win32::NetworkManagement::IpHelper::{
    GetExtendedTcpTable, GetExtendedUdpTable, MIB_TCP6TABLE_OWNER_PID, MIB_TCPTABLE_OWNER_PID,
    MIB_UDP6TABLE_OWNER_PID, MIB_UDPTABLE_OWNER_PID, TCP_TABLE_OWNER_PID_ALL, UDP_TABLE_OWNER_PID,
};
#[cfg(target_os = "windows")]
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6};
#[cfg(target_os = "windows")]
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppIdentity {
    pub app_id: String,
    pub name: String,
    pub bundle_path: Option<String>,
}

/// Normalizes a Windows executable path for stable storage and display:
/// strips `\\?\` extended-length prefix, converts `/` to `\`, and uppercases drive letter.
pub fn normalize_app_id(path: &str) -> String {
    let mut s = path.trim().replace('/', "\\");
    if let Some(rest) = s.strip_prefix(r"\\?\") {
        s = rest.to_string();
    }
    let bytes = s.as_bytes();
    if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
        let mut chars: Vec<char> = s.chars().collect();
        chars[0] = chars[0].to_ascii_uppercase();
        s = chars.into_iter().collect();
    }
    s
}

/// Case-insensitive lookup key for Windows paths.
pub fn app_id_key(app_id: &str) -> String {
    normalize_app_id(app_id).to_ascii_lowercase()
}

pub fn exe_basename(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn stem_display_name(path: &str) -> String {
    let base = exe_basename(path);
    if base.len() > 4 && base[base.len() - 4..].eq_ignore_ascii_case(".exe") {
        base[..base.len() - 4].to_string()
    } else {
        base.to_string()
    }
}

#[cfg(target_os = "windows")]
extern "system" {
    fn GetFileVersionInfoSizeW(lptstr_filename: *const u16, lpdw_handle: *mut u32) -> u32;
    fn GetFileVersionInfoW(
        lptstr_filename: *const u16,
        dw_handle: u32,
        dw_len: u32,
        lp_data: *mut c_void,
    ) -> i32;
    fn VerQueryValueW(
        p_block: *const c_void,
        lp_sub_block: *const u16,
        lplp_buffer: *mut *mut c_void,
        pu_len: *mut u32,
    ) -> i32;
}

#[cfg(target_os = "windows")]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
fn read_wide_ptr(ptr: *const u16, max_chars: usize) -> String {
    if ptr.is_null() || max_chars == 0 {
        return String::new();
    }
    unsafe {
        let slice = std::slice::from_raw_parts(ptr, max_chars);
        let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
        String::from_utf16_lossy(&slice[..end]).trim().to_string()
    }
}

#[cfg(target_os = "windows")]
fn query_pe_version_string(buf: &[u8], lang_cp: &str, key: &str) -> Option<String> {
    let sub = format!(r"\StringFileInfo\{lang_cp}\{key}");
    let sub_w = to_wide_null(&sub);
    let mut val_ptr: *mut c_void = null_mut();
    let mut val_len: u32 = 0;
    let ok = unsafe {
        VerQueryValueW(
            buf.as_ptr() as *const c_void,
            sub_w.as_ptr(),
            &mut val_ptr,
            &mut val_len,
        )
    };
    if ok == 0 || val_ptr.is_null() || val_len == 0 {
        return None;
    }
    let text = read_wide_ptr(val_ptr as *const u16, val_len as usize);
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

#[cfg(target_os = "windows")]
fn read_pe_display_name(path: &str) -> Option<String> {
    static NAME_CACHE: OnceLock<Mutex<HashMap<String, Option<String>>>> = OnceLock::new();
    let key = app_id_key(path);
    let cache = NAME_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(cached) = guard.get(&key) {
            return cached.clone();
        }
    }

    let resolved = (|| -> Option<String> {
        let path_w = to_wide_null(path);
        let mut handle = 0u32;
        let size = unsafe { GetFileVersionInfoSizeW(path_w.as_ptr(), &mut handle) };
        if size == 0 || size > 4 * 1024 * 1024 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        let ok = unsafe {
            GetFileVersionInfoW(
                path_w.as_ptr(),
                0,
                size,
                buf.as_mut_ptr() as *mut c_void,
            )
        };
        if ok == 0 {
            return None;
        }

        let mut lang_candidates: Vec<String> = Vec::new();
        let tr_w = to_wide_null(r"\VarFileInfo\Translation");
        let mut tr_ptr: *mut c_void = null_mut();
        let mut tr_len: u32 = 0;
        let tr_ok = unsafe {
            VerQueryValueW(
                buf.as_ptr() as *const c_void,
                tr_w.as_ptr(),
                &mut tr_ptr,
                &mut tr_len,
            )
        };
        if tr_ok != 0 && !tr_ptr.is_null() && tr_len >= 4 {
            let count = (tr_len as usize) / 4;
            let pairs = unsafe { std::slice::from_raw_parts(tr_ptr as *const u16, count * 2) };
            for pair in pairs.chunks_exact(2).take(4) {
                lang_candidates.push(format!("{:04X}{:04X}", pair[0], pair[1]));
            }
        }
        lang_candidates.push("040904B0".to_string());
        lang_candidates.push("040904E4".to_string());
        lang_candidates.push("080404B0".to_string());

        for field in ["FileDescription", "ProductName"] {
            for lang in &lang_candidates {
                if let Some(name) = query_pe_version_string(&buf, lang, field) {
                    return Some(name);
                }
            }
        }
        None
    })();

    if let Ok(mut guard) = cache.lock() {
        if guard.len() > 2048 {
            guard.clear();
        }
        guard.insert(key, resolved.clone());
    }
    resolved
}

#[cfg(not(target_os = "windows"))]
fn read_pe_display_name(_path: &str) -> Option<String> {
    None
}

/// Resolves a Windows executable path to its normalized AppIdentity.
/// Display name prefers PE `FileDescription` / `ProductName`, falling back to filename stem.
pub fn resolve_app_identity(exec_path: &str) -> Option<AppIdentity> {
    let normalized = normalize_app_id(exec_path);
    if normalized.is_empty() {
        return None;
    }
    let stem = stem_display_name(&normalized);
    if stem.is_empty() {
        return None;
    }
    let name = read_pe_display_name(&normalized).unwrap_or(stem);
    Some(AppIdentity {
        app_id: normalized.clone(),
        name,
        bundle_path: Some(normalized),
    })
}

#[cfg(target_os = "windows")]
pub fn query_process_image(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(
            h,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        );
        let _ = CloseHandle(h);
        ok.ok()?;
        Some(normalize_app_id(&String::from_utf16_lossy(
            &buf[..len as usize],
        )))
    }
}

#[cfg(not(target_os = "windows"))]
pub fn query_process_image(_pid: u32) -> Option<String> {
    None
}

#[cfg(target_os = "windows")]
pub fn pid_belongs_to_app(pid: i32, expected_app_id: &str) -> bool {
    if pid <= 0 || expected_app_id.trim().is_empty() {
        return false;
    }
    let Some(path) = query_process_image(pid as u32) else {
        return false;
    };
    app_id_key(&path) == app_id_key(expected_app_id)
}

#[cfg(not(target_os = "windows"))]
pub fn pid_belongs_to_app(_pid: i32, _expected_app_id: &str) -> bool {
    false
}

#[cfg(target_os = "windows")]
pub fn snapshot_running_app_pids() -> HashMap<String, (AppIdentity, Vec<i32>)> {
    let mut map: HashMap<String, (AppIdentity, Vec<i32>)> = HashMap::new();
    unsafe {
        let snap = match CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            Ok(h) if h != INVALID_HANDLE_VALUE => h,
            _ => return map,
        };
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        if Process32FirstW(snap, &mut entry).is_ok() {
            loop {
                let pid = entry.th32ProcessID;
                if pid > 4 {
                    if let Some(path) = query_process_image(pid) {
                        if let Some(ident) = resolve_app_identity(&path) {
                            let e = map
                                .entry(ident.app_id.clone())
                                .or_insert_with(|| (ident, Vec::new()));
                            e.1.push(pid as i32);
                        }
                    }
                }
                if Process32NextW(snap, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snap);
    }
    map
}

#[cfg(not(target_os = "windows"))]
pub fn snapshot_running_app_pids() -> HashMap<String, (AppIdentity, Vec<i32>)> {
    HashMap::new()
}

/// Enumerates existing non-listening TCP and UDP local ports grouped by owning PID:
/// returns `pid -> (tcp_ports, udp_ports)`.
#[cfg(target_os = "windows")]
pub fn snapshot_existing_ports_by_pid() -> HashMap<u32, (Vec<u16>, Vec<u16>)> {
    let mut out: HashMap<u32, (Vec<u16>, Vec<u16>)> = HashMap::new();
    const MIB_TCP_STATE_CLOSED: u32 = 1;
    const MIB_TCP_STATE_LISTEN: u32 = 2;

    // TCP IPv4
    if let Some(buf) = fetch_tcp_table(AF_INET.0 as u32) {
        let table = unsafe { &*(buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID) };
        let rows = unsafe {
            std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize)
        };
        for row in rows {
            if row.dwState == MIB_TCP_STATE_CLOSED || row.dwState == MIB_TCP_STATE_LISTEN {
                continue;
            }
            let port = u16::from_be(row.dwLocalPort as u16);
            if port != 0 && row.dwOwningPid > 0 {
                out.entry(row.dwOwningPid).or_default().0.push(port);
            }
        }
    }

    // TCP IPv6
    if let Some(buf) = fetch_tcp_table(AF_INET6.0 as u32) {
        let table = unsafe { &*(buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID) };
        let rows = unsafe {
            std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize)
        };
        for row in rows {
            if row.dwState == MIB_TCP_STATE_CLOSED || row.dwState == MIB_TCP_STATE_LISTEN {
                continue;
            }
            let port = u16::from_be(row.dwLocalPort as u16);
            if port != 0 && row.dwOwningPid > 0 {
                out.entry(row.dwOwningPid).or_default().0.push(port);
            }
        }
    }

    // UDP IPv4
    if let Some(buf) = fetch_udp_table(AF_INET.0 as u32) {
        let table = unsafe { &*(buf.as_ptr() as *const MIB_UDPTABLE_OWNER_PID) };
        let rows = unsafe {
            std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize)
        };
        for row in rows {
            let port = u16::from_be(row.dwLocalPort as u16);
            if port != 0 && row.dwOwningPid > 0 {
                out.entry(row.dwOwningPid).or_default().1.push(port);
            }
        }
    }

    // UDP IPv6
    if let Some(buf) = fetch_udp_table(AF_INET6.0 as u32) {
        let table = unsafe { &*(buf.as_ptr() as *const MIB_UDP6TABLE_OWNER_PID) };
        let rows = unsafe {
            std::slice::from_raw_parts(table.table.as_ptr(), table.dwNumEntries as usize)
        };
        for row in rows {
            let port = u16::from_be(row.dwLocalPort as u16);
            if port != 0 && row.dwOwningPid > 0 {
                out.entry(row.dwOwningPid).or_default().1.push(port);
            }
        }
    }

    let _ = null::<u8>();
    out
}

#[cfg(target_os = "windows")]
fn fetch_tcp_table(family: u32) -> Option<Vec<u8>> {
    let mut size = 0u32;
    let rc = unsafe {
        GetExtendedTcpTable(None, &mut size, false, family, TCP_TABLE_OWNER_PID_ALL, 0)
    };
    if rc != ERROR_INSUFFICIENT_BUFFER.0 && rc != ERROR_SUCCESS.0 {
        return None;
    }
    if size == 0 {
        return None;
    }
    // Add headroom in case connections open between calls.
    let mut buf = vec![0u8; size as usize + 4096];
    let mut alloc = buf.len() as u32;
    let rc = unsafe {
        GetExtendedTcpTable(
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut alloc,
            false,
            family,
            TCP_TABLE_OWNER_PID_ALL,
            0,
        )
    };
    if rc == ERROR_SUCCESS.0 {
        Some(buf)
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
fn fetch_udp_table(family: u32) -> Option<Vec<u8>> {
    let mut size = 0u32;
    let rc = unsafe {
        GetExtendedUdpTable(None, &mut size, false, family, UDP_TABLE_OWNER_PID, 0)
    };
    if rc != ERROR_INSUFFICIENT_BUFFER.0 && rc != ERROR_SUCCESS.0 {
        return None;
    }
    if size == 0 {
        return None;
    }
    let mut buf = vec![0u8; size as usize + 2048];
    let mut alloc = buf.len() as u32;
    let rc = unsafe {
        GetExtendedUdpTable(
            Some(buf.as_mut_ptr() as *mut c_void),
            &mut alloc,
            false,
            family,
            UDP_TABLE_OWNER_PID,
            0,
        )
    };
    if rc == ERROR_SUCCESS.0 {
        Some(buf)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_windows_paths() {
        assert_eq!(
            normalize_app_id(r"\\?\c:/Program Files/Google/Chrome/chrome.exe"),
            r"C:\Program Files\Google\Chrome\chrome.exe"
        );
        assert_eq!(
            app_id_key(r"c:\Windows\System32\curl.exe"),
            r"c:\windows\system32\curl.exe"
        );
    }

    #[test]
    fn resolves_windows_exe_stem() {
        let ident =
            resolve_app_identity(r"c:\Windows\System32\curl.exe").expect("should resolve");
        assert_eq!(ident.app_id, r"C:\Windows\System32\curl.exe");
        assert_eq!(
            ident.bundle_path.as_deref(),
            Some(r"C:\Windows\System32\curl.exe")
        );
        assert!(!ident.name.is_empty());
    }

    #[test]
    fn ignores_empty_path() {
        assert_eq!(resolve_app_identity("   "), None);
    }
}
