use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

#[cfg(target_os = "windows")]
const DAEMON_LOG_PATH: &str = r"C:\ProgramData\nnShaper\logs\nnshaperd.log";

use serde::{Deserialize, Serialize};

#[cfg(target_os = "windows")]
use std::ffi::c_void;
#[cfg(target_os = "windows")]
use std::ptr::null_mut;
#[cfg(target_os = "windows")]
use windows::core::PCWSTR;
#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HWND, RECT};
#[cfg(target_os = "windows")]
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW, HKEY,
    HKEY_CURRENT_USER, KEY_READ, KEY_WRITE, REG_SZ,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::Threading::{GetExitCodeProcess, WaitForSingleObject, INFINITE};
#[cfg(target_os = "windows")]
use windows::Win32::UI::Shell::{
    SHQueryUserNotificationState, ShellExecuteExW, QUNS_PRESENTATION_MODE,
    QUNS_RUNNING_D3D_FULL_SCREEN, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
};
#[cfg(target_os = "windows")]
use windows::Win32::UI::WindowsAndMessaging::{
    GetClassNameW, GetDesktopWindow, GetForegroundWindow, GetShellWindow, GetWindowLongW,
    GetWindowRect, GetWindowThreadProcessId, IsIconic, IsWindowVisible, IsZoomed, GWL_STYLE,
    SW_HIDE, WS_CAPTION,
};

const RUN_SUBKEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_VALUE_NAME: &str = "nnShaper";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiSettings {
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_speed_unit")]
    pub speed_unit: String,
    #[serde(default = "default_noise_threshold")]
    pub noise_threshold: u64,
    #[serde(default = "default_show_pill")]
    pub show_pill: bool,
    #[serde(default)]
    pub pill_muted: bool,
    #[serde(default = "default_hide_pill_in_fullscreen")]
    pub hide_pill_in_fullscreen: bool,
    #[serde(default)]
    pub pill_x: Option<i32>,
    #[serde(default)]
    pub pill_y: Option<i32>,
    #[serde(default)]
    pub launch_at_login: bool,
}

fn default_language() -> String {
    "system".to_string()
}
fn default_speed_unit() -> String {
    "MB/s".to_string()
}
fn default_noise_threshold() -> u64 {
    1024
}
fn default_show_pill() -> bool {
    true
}
fn default_hide_pill_in_fullscreen() -> bool {
    true
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            language: default_language(),
            speed_unit: default_speed_unit(),
            noise_threshold: default_noise_threshold(),
            show_pill: default_show_pill(),
            pill_muted: false,
            hide_pill_in_fullscreen: default_hide_pill_in_fullscreen(),
            pill_x: None,
            pill_y: None,
            launch_at_login: false,
        }
    }
}

#[cfg(target_os = "windows")]
fn is_foreground_window_fullscreen(pill_hwnd: Option<isize>) -> bool {
    unsafe {
        let fg = GetForegroundWindow();
        if fg.0.is_null() {
            return false;
        }
        if fg == GetDesktopWindow() || fg == GetShellWindow() {
            return false;
        }
        if !IsWindowVisible(fg).as_bool() || IsIconic(fg).as_bool() {
            return false;
        }

        let mut fg_pid = 0u32;
        GetWindowThreadProcessId(fg, Some(&mut fg_pid));
        if fg_pid == std::process::id() {
            return false;
        }

        let mut class_buf = [0u16; 64];
        let class_len = GetClassNameW(fg, &mut class_buf);
        if class_len > 0 {
            let class_name = String::from_utf16_lossy(&class_buf[..class_len as usize]);
            if matches!(
                class_name.as_str(),
                "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
            ) {
                return false;
            }
        }

        let fg_mon = MonitorFromWindow(fg, MONITOR_DEFAULTTONEAREST);
        if fg_mon.0.is_null() {
            return false;
        }
        if let Some(raw_pill) = pill_hwnd {
            let pill_mon = MonitorFromWindow(HWND(raw_pill as *mut c_void), MONITOR_DEFAULTTONEAREST);
            if !pill_mon.0.is_null() && pill_mon != fg_mon {
                return false;
            }
        }

        let mut mi = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(fg_mon, &mut mi).as_bool() {
            return false;
        }

        let mut win_rect = RECT::default();
        if GetWindowRect(fg, &mut win_rect).is_err() {
            return false;
        }

        let mon = mi.rcMonitor;
        let covers_monitor = win_rect.left <= mon.left
            && win_rect.top <= mon.top
            && win_rect.right >= mon.right
            && win_rect.bottom >= mon.bottom;
        if !covers_monitor {
            return false;
        }

        let style = GetWindowLongW(fg, GWL_STYLE);
        let caption = WS_CAPTION.0 as i32;
        if IsZoomed(fg).as_bool() && (style & caption) == caption {
            return false;
        }

        true
    }
}

#[cfg(target_os = "windows")]
pub fn is_fullscreen_app_active(pill_hwnd: Option<isize>) -> bool {
    let notif_fullscreen = unsafe {
        matches!(
            SHQueryUserNotificationState(),
            Ok(QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
        )
    };
    notif_fullscreen || is_foreground_window_fullscreen(pill_hwnd)
}

#[cfg(not(target_os = "windows"))]
pub fn is_fullscreen_app_active(_pill_hwnd: Option<isize>) -> bool {
    false
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResolvedExe {
    pub app_id: String,
    pub name: String,
    pub bundle_path: String,
}

fn settings_file_path() -> PathBuf {
    if let Ok(appdata) = std::env::var("APPDATA") {
        PathBuf::from(appdata).join("nnShaper").join("ui-settings.json")
    } else {
        PathBuf::from("ui-settings.json")
    }
}

pub fn normalize_noise_threshold(val: u64) -> u64 {
    if val == 0 {
        0
    } else {
        default_noise_threshold()
    }
}

pub fn load_settings() -> UiSettings {
    let path = settings_file_path();
    let mut settings = fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<UiSettings>(&raw).ok())
        .unwrap_or_default();
    settings.noise_threshold = normalize_noise_threshold(settings.noise_threshold);
    settings.launch_at_login = is_launch_at_login_enabled();
    settings
}

pub fn save_settings(settings: &UiSettings) {
    let path = settings_file_path();
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = fs::write(path, json);
    }
}

#[cfg(target_os = "windows")]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
pub fn is_launch_at_login_enabled() -> bool {
    unsafe {
        let sub = to_wide_null(RUN_SUBKEY);
        let name = to_wide_null(RUN_VALUE_NAME);
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), 0, KEY_READ, &mut hkey)
            != ERROR_SUCCESS
        {
            return false;
        }
        let mut size = 0u32;
        let rc = RegQueryValueExW(hkey, PCWSTR(name.as_ptr()), None, None, None, Some(&mut size));
        let _ = RegCloseKey(hkey);
        rc == ERROR_SUCCESS && size > 0
    }
}

#[cfg(not(target_os = "windows"))]
pub fn is_launch_at_login_enabled() -> bool {
    false
}

#[cfg(target_os = "windows")]
pub fn set_launch_at_login(enabled: bool) -> Result<(), String> {
    unsafe {
        let sub = to_wide_null(RUN_SUBKEY);
        let name = to_wide_null(RUN_VALUE_NAME);
        let mut hkey = HKEY::default();
        let rc = RegOpenKeyExW(HKEY_CURRENT_USER, PCWSTR(sub.as_ptr()), 0, KEY_WRITE, &mut hkey);
        if rc != ERROR_SUCCESS {
            return Err(format!("RegOpenKeyExW failed: {}", rc.0));
        }

        let res = if enabled {
            let exe = std::env::current_exe().map_err(|e| e.to_string())?;
            let quoted = format!("\"{}\"", exe.display());
            let val_w = to_wide_null(&quoted);
            let byte_slice =
                std::slice::from_raw_parts(val_w.as_ptr() as *const u8, val_w.len() * 2);
            RegSetValueExW(hkey, PCWSTR(name.as_ptr()), 0, REG_SZ, Some(byte_slice))
        } else {
            let del = RegDeleteValueW(hkey, PCWSTR(name.as_ptr()));
            if del.0 == 2 {
                // ERROR_FILE_NOT_FOUND: already absent
                ERROR_SUCCESS
            } else {
                del
            }
        };
        let _ = RegCloseKey(hkey);
        if res == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(format!("registry update failed: {}", res.0))
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn set_launch_at_login(_enabled: bool) -> Result<(), String> {
    Ok(())
}

pub fn find_daemon_executable() -> Option<PathBuf> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let candidates = [
        dir.join("resources").join("daemon").join("nnshaperd.exe"),
        dir.join("daemon").join("nnshaperd.exe"),
        dir.join("nnshaperd.exe"),
        dir.join("..").join("resources").join("daemon").join("nnshaperd.exe"),
        dir.join("..")
            .join("..")
            .join("..")
            .join("daemon")
            .join("target")
            .join("release")
            .join("nnshaperd.exe"),
    ];
    candidates.into_iter().find(|p| p.exists())
}

fn read_latest_log_error(path: &Path, prev_len: u64) -> Option<String> {
    let mut file = fs::File::open(path).ok()?;
    let cur_len = file.metadata().ok()?.len();
    let offset = if cur_len >= prev_len { prev_len } else { 0 };
    if cur_len == offset {
        return None;
    }
    file.seek(SeekFrom::Start(offset)).ok()?;
    let mut buf = Vec::new();
    file.read_to_end(&mut buf).ok()?;
    let tail = String::from_utf8_lossy(&buf);

    let mut last_non_empty: Option<String> = None;
    for line in tail.lines().rev() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if last_non_empty.is_none() {
            last_non_empty = Some(trimmed.to_string());
        }
        if let Some((_, rest)) = trimmed.split_once("[ERROR]") {
            let msg = rest.trim();
            if !msg.is_empty() {
                return Some(msg.to_string());
            }
        }
    }
    last_non_empty
}

#[cfg(target_os = "windows")]
pub fn run_daemon_admin_action(flag: &str) -> Result<(), String> {
    let daemon_exe = find_daemon_executable()
        .ok_or_else(|| "Could not find nnshaperd.exe in application resources.".to_string())?;
    let prev_log_len = fs::metadata(DAEMON_LOG_PATH).map(|m| m.len()).unwrap_or(0);
    let verb_w = to_wide_null("runas");
    let file_w = to_wide_null(&daemon_exe.display().to_string());
    let params_w = to_wide_null(flag);
    let dir_w = daemon_exe
        .parent()
        .map(|p| to_wide_null(&p.display().to_string()));

    unsafe {
        let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
        sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        sei.fMask = SEE_MASK_NOCLOSEPROCESS;
        sei.lpVerb = PCWSTR(verb_w.as_ptr());
        sei.lpFile = PCWSTR(file_w.as_ptr());
        sei.lpParameters = PCWSTR(params_w.as_ptr());
        if let Some(ref d) = dir_w {
            sei.lpDirectory = PCWSTR(d.as_ptr());
        }
        sei.nShow = SW_HIDE.0;

        ShellExecuteExW(&mut sei).map_err(|e| format!("UAC canceled or failed: {e}"))?;
        if sei.hProcess.0.is_null() {
            return Err("Failed to obtain elevated process handle.".to_string());
        }
        WaitForSingleObject(sei.hProcess, INFINITE);
        let mut exit_code = 0u32;
        let _ = GetExitCodeProcess(sei.hProcess, &mut exit_code);
        let _ = CloseHandle(sei.hProcess);
        if exit_code == 0 {
            Ok(())
        } else if let Some(detail) = read_latest_log_error(Path::new(DAEMON_LOG_PATH), prev_log_len)
        {
            Err(format!(
                "nnshaperd {flag} failed (code {exit_code}): {detail}"
            ))
        } else {
            Err(format!("nnshaperd {flag} exited with code {exit_code}"))
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn run_daemon_admin_action(_flag: &str) -> Result<(), String> {
    Err("Supported on Windows only".to_string())
}

pub fn normalize_exe_path(raw: &str) -> String {
    let mut s = raw.trim().replace('/', "\\");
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
fn read_pe_display_name(path: &str) -> Option<String> {
    let path_w = to_wide_null(path);
    let mut h = 0u32;
    let size = unsafe { GetFileVersionInfoSizeW(path_w.as_ptr(), &mut h) };
    if size == 0 || size > 4 * 1024 * 1024 {
        return None;
    }
    let mut buf = vec![0u8; size as usize];
    if unsafe { GetFileVersionInfoW(path_w.as_ptr(), 0, size, buf.as_mut_ptr() as *mut c_void) }
        == 0
    {
        return None;
    }

    let mut langs = Vec::new();
    let tr_w = to_wide_null(r"\VarFileInfo\Translation");
    let mut tr_ptr: *mut c_void = null_mut();
    let mut tr_len = 0u32;
    if unsafe {
        VerQueryValueW(
            buf.as_ptr() as *const c_void,
            tr_w.as_ptr(),
            &mut tr_ptr,
            &mut tr_len,
        )
    } != 0
        && !tr_ptr.is_null()
        && tr_len >= 4
    {
        let pairs = unsafe {
            std::slice::from_raw_parts(tr_ptr as *const u16, (tr_len as usize / 4) * 2)
        };
        for pair in pairs.chunks_exact(2).take(4) {
            langs.push(format!("{:04X}{:04X}", pair[0], pair[1]));
        }
    }
    langs.extend(
        ["040904B0", "040904E4", "080404B0"]
            .into_iter()
            .map(String::from),
    );

    for key in ["FileDescription", "ProductName"] {
        for lang in &langs {
            let sub = to_wide_null(&format!(r"\StringFileInfo\{lang}\{key}"));
            let mut val_ptr: *mut c_void = null_mut();
            let mut val_len = 0u32;
            if unsafe {
                VerQueryValueW(
                    buf.as_ptr() as *const c_void,
                    sub.as_ptr(),
                    &mut val_ptr,
                    &mut val_len,
                )
            } != 0
                && !val_ptr.is_null()
                && val_len > 0
            {
                let slice =
                    unsafe { std::slice::from_raw_parts(val_ptr as *const u16, val_len as usize) };
                let end = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
                let text = String::from_utf16_lossy(&slice[..end]).trim().to_string();
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
    }
    None
}

#[cfg(not(target_os = "windows"))]
fn read_pe_display_name(_path: &str) -> Option<String> {
    None
}

pub fn resolve_exe_paths(paths: &[String]) -> Vec<ResolvedExe> {
    paths
        .iter()
        .filter_map(|raw| {
            let norm = normalize_exe_path(raw);
            if norm.is_empty() {
                return None;
            }
            let file_name = Path::new(&norm).file_name()?.to_string_lossy().into_owned();
            let stem = if file_name.len() > 4 && file_name[file_name.len() - 4..].eq_ignore_ascii_case(".exe") {
                file_name[..file_name.len() - 4].to_string()
            } else {
                file_name
            };
            let name = read_pe_display_name(&norm).unwrap_or(stem);
            Some(ResolvedExe {
                app_id: norm.clone(),
                name,
                bundle_path: norm,
            })
        })
        .collect()
}

#[cfg(target_os = "windows")]
fn system_prefers_zh() -> bool {
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    // PRIMARYLANGID(langid) == LANG_CHINESE (0x04)
    unsafe { (GetUserDefaultUILanguage() & 0x03FF) == 0x0004 }
}

#[cfg(not(target_os = "windows"))]
fn system_prefers_zh() -> bool {
    for key in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(val) = std::env::var(key) {
            let lower = val.trim().to_ascii_lowercase();
            if !lower.is_empty() {
                return lower.starts_with("zh");
            }
        }
    }
    false
}

pub fn is_zh_language(lang_pref: &str) -> bool {
    let lower = lang_pref.trim().to_ascii_lowercase();
    if lower == "en" || lower.starts_with("en-") {
        false
    } else if lower.starts_with("zh") {
        true
    } else {
        system_prefers_zh()
    }
}

#[cfg(test)]
mod tests {
    use super::{is_zh_language, normalize_noise_threshold, read_latest_log_error};
    use std::fs;

    #[test]
    fn explicit_language_preferences() {
        assert!(is_zh_language("zh-Hans"));
        assert!(is_zh_language("zh-CN"));
        assert!(!is_zh_language("en"));
        assert!(!is_zh_language("en-US"));
    }

    #[test]
    fn normalize_noise_threshold_maps_legacy_values() {
        assert_eq!(normalize_noise_threshold(0), 0);
        assert_eq!(normalize_noise_threshold(1024), 1024);
        assert_eq!(normalize_noise_threshold(5120), 1024);
        assert_eq!(normalize_noise_threshold(10240), 1024);
    }

    #[test]
    fn read_latest_log_error_reads_tail_and_handles_rotation() {
        let dir = std::env::temp_dir().join(format!("nnshaper_sys_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp dir");
        let log_path = dir.join("nnshaperd.log");

        let initial = "[2026-12-22 10:00:00] [ERROR] old error\n";
        fs::write(&log_path, initial).expect("write initial");
        let prev_len = initial.len() as u64;

        // No new bytes -> None (does not re-surface old error).
        assert_eq!(read_latest_log_error(&log_path, prev_len), None);

        // Append new error + trailing info -> picks latest [ERROR] from new tail.
        let combined = format!(
            "{initial}[2026-12-22 10:01:00] [INFO] starting\n[2026-12-22 10:01:01] [ERROR] --install-service: copy failed\n[2026-12-22 10:01:02] [INFO] done\n"
        );
        fs::write(&log_path, &combined).expect("write combined");
        assert_eq!(
            read_latest_log_error(&log_path, prev_len).as_deref(),
            Some("--install-service: copy failed")
        );

        // Simulate rotation where current file is smaller than prev_len.
        let rotated = "[2026-12-22 11:00:00] [ERROR] fresh error after rotate\n";
        fs::write(&log_path, rotated).expect("write rotated");
        assert_eq!(
            read_latest_log_error(&log_path, combined.len() as u64).as_deref(),
            Some("fresh error after rotate")
        );

        let _ = fs::remove_dir_all(&dir);
    }
}
