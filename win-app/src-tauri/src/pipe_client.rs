use std::collections::VecDeque;
use std::io::{BufRead, BufReader, Read, Write};
use std::mem::zeroed;
use std::ptr::null_mut;

use serde::{Deserialize, Serialize};

#[cfg(target_os = "windows")]
use windows::core::PCWSTR;
#[cfg(target_os = "windows")]
use windows::Win32::Foundation::{
    CloseHandle, ERROR_PIPE_BUSY, ERROR_SUCCESS, GENERIC_READ, GENERIC_WRITE, HANDLE,
    INVALID_HANDLE_VALUE,
};
#[cfg(target_os = "windows")]
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetBestRoute2, GetIfTable2, IF_TYPE_IEEE80211, IF_TYPE_SOFTWARE_LOOPBACK,
    IF_TYPE_TUNNEL, MIB_IF_ROW2, MIB_IF_TABLE2, MIB_IPFORWARD_ROW2,
};
#[cfg(target_os = "windows")]
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
#[cfg(target_os = "windows")]
use windows::Win32::Networking::WinSock::{AF_INET, SOCKADDR_IN, SOCKADDR_INET};
#[cfg(target_os = "windows")]
use windows::Win32::Storage::FileSystem::{
    CreateFileW, ReadFile, WriteFile, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_NONE, OPEN_EXISTING,
};
#[cfg(target_os = "windows")]
use windows::Win32::System::Pipes::WaitNamedPipeW;

pub const DEFAULT_PIPE_NAME: &str = r"\\.\pipe\nnshaper";
const HISTORY_LEN: usize = 60;

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GlobalRule {
    pub download_limit_bps: Option<u64>,
    pub upload_limit_bps: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppRule {
    pub app_id: String,
    pub download_limit_bps: Option<u64>,
    pub upload_limit_bps: Option<u64>,
    pub blocked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct SpeedPoint {
    pub rx_bps: u64,
    pub tx_bps: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppTrafficEntry {
    pub app_id: String,
    pub name: String,
    pub bundle_path: Option<String>,
    pub rx_bps: u64,
    pub tx_bps: u64,
    pub session_rx_bytes: u64,
    pub session_tx_bytes: u64,
    pub pids: Vec<i32>,
    pub active_ports_count: usize,
    pub rule: Option<AppRule>,
    #[serde(default)]
    pub last_active_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DaemonSnapshot {
    pub primary_interface: String,
    pub global_rx_bps: u64,
    pub global_tx_bps: u64,
    pub session_rx_bytes: u64,
    pub session_tx_bytes: u64,
    pub shaper_enabled: bool,
    pub shaper_available: bool,
    pub history: Vec<SpeedPoint>,
    pub apps: Vec<AppTrafficEntry>,
    #[serde(default)]
    pub global_rule: Option<GlobalRule>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotPayload {
    pub daemon_connected: bool,
    pub snapshot: DaemonSnapshot,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum StatsRange {
    Today,
    Days7,
    Days30,
    ThisMonth,
    Months12,
    AllTime,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrafficBucket {
    pub label: String,
    pub bucket_key: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppStatsEntry {
    pub app_id: String,
    pub app_key: String,
    pub name: String,
    pub bundle_path: Option<String>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub last_seen_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrafficStatsResponse {
    pub range: StatsRange,
    pub granularity: String,
    pub selected_app_key: Option<String>,
    pub selected_app_name: Option<String>,
    pub total_rx_bytes: u64,
    pub total_tx_bytes: u64,
    pub apps_total_rx_bytes: u64,
    pub apps_total_tx_bytes: u64,
    pub buckets: Vec<TrafficBucket>,
    pub apps: Vec<AppStatsEntry>,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum Request {
    Ping,
    GetSnapshot,
    SetRule {
        app_id: String,
        download_limit_bps: Option<u64>,
        upload_limit_bps: Option<u64>,
        blocked: bool,
    },
    SetGlobalRule {
        download_limit_bps: Option<u64>,
        upload_limit_bps: Option<u64>,
    },
    ResetAll,
    SetEnabled {
        enabled: bool,
    },
    GetTrafficStats {
        range: StatsRange,
        #[serde(default)]
        app_key: Option<String>,
        #[serde(default)]
        top_n: Option<usize>,
    },
    ClearTrafficHistory {
        #[serde(default)]
        app_key: Option<String>,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub version: Option<String>,
    #[serde(default)]
    pub shaper_available: Option<bool>,
    #[serde(default)]
    pub enabled: Option<bool>,
    #[serde(default)]
    pub snapshot: Option<DaemonSnapshot>,
    #[serde(default)]
    pub stats: Option<TrafficStatsResponse>,
}

#[cfg(target_os = "windows")]
fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(target_os = "windows")]
struct PipeHandle(HANDLE);

#[cfg(target_os = "windows")]
impl PipeHandle {
    fn open(pipe_name: &str) -> Result<Self, String> {
        let wide = to_wide_null(pipe_name);
        for attempt in 0..2 {
            let h = unsafe {
                CreateFileW(
                    PCWSTR(wide.as_ptr()),
                    GENERIC_READ.0 | GENERIC_WRITE.0,
                    FILE_SHARE_NONE,
                    None,
                    OPEN_EXISTING,
                    FILE_ATTRIBUTE_NORMAL,
                    None,
                )
            };
            match h {
                Ok(handle) if handle != INVALID_HANDLE_VALUE => return Ok(Self(handle)),
                Err(e) => {
                    let code = (e.code().0 as u32) & 0xFFFF;
                    if code == ERROR_PIPE_BUSY.0 && attempt == 0 {
                        let _ = unsafe { WaitNamedPipeW(PCWSTR(wide.as_ptr()), 800) };
                        continue;
                    }
                    return Err(format!("connect pipe failed: code {code}"));
                }
                _ => return Err("invalid pipe handle".to_string()),
            }
        }
        Err("connect pipe busy".to_string())
    }
}

#[cfg(target_os = "windows")]
impl Read for PipeHandle {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let mut read_bytes = 0u32;
        unsafe {
            ReadFile(self.0, Some(buf), Some(&mut read_bytes), None)
                .map_err(|e| std::io::Error::from_raw_os_error(((e.code().0 as u32) & 0xFFFF) as i32))?;
        }
        Ok(read_bytes as usize)
    }
}

#[cfg(target_os = "windows")]
impl Write for PipeHandle {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut written = 0u32;
        unsafe {
            WriteFile(self.0, Some(buf), Some(&mut written), None)
                .map_err(|e| std::io::Error::from_raw_os_error(((e.code().0 as u32) & 0xFFFF) as i32))?;
        }
        Ok(written as usize)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(target_os = "windows")]
impl Drop for PipeHandle {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

#[cfg(target_os = "windows")]
pub fn send_request(req: &Request) -> Result<Response, String> {
    let mut handle = PipeHandle::open(DEFAULT_PIPE_NAME)?;
    let mut payload = serde_json::to_string(req).map_err(|e| e.to_string())?;
    payload.push('\n');
    handle
        .write_all(payload.as_bytes())
        .map_err(|e| format!("pipe write failed: {e}"))?;
    let mut reader = BufReader::new(handle);
    let mut line = String::new();
    let n = reader
        .read_line(&mut line)
        .map_err(|e| format!("pipe read failed: {e}"))?;
    if n == 0 {
        return Err("pipe closed".to_string());
    }
    serde_json::from_str::<Response>(line.trim()).map_err(|e| format!("bad json: {e}"))
}

#[cfg(not(target_os = "windows"))]
pub fn send_request(_req: &Request) -> Result<Response, String> {
    Err("Named pipe unavailable on non-Windows host".to_string())
}

pub fn get_snapshot() -> Result<DaemonSnapshot, String> {
    let resp = send_request(&Request::GetSnapshot)?;
    if !resp.ok {
        return Err(resp.error.unwrap_or_else(|| "daemon error".to_string()));
    }
    resp.snapshot
        .ok_or_else(|| "missing snapshot in response".to_string())
}

pub fn set_rule(
    app_id: String,
    download_limit_bps: Option<u64>,
    upload_limit_bps: Option<u64>,
    blocked: bool,
) -> Result<(), String> {
    let resp = send_request(&Request::SetRule {
        app_id,
        download_limit_bps,
        upload_limit_bps,
        blocked,
    })?;
    if resp.ok {
        Ok(())
    } else {
        Err(resp.error.unwrap_or_else(|| "set_rule failed".to_string()))
    }
}

pub fn set_global_rule(
    download_limit_bps: Option<u64>,
    upload_limit_bps: Option<u64>,
) -> Result<(), String> {
    let resp = send_request(&Request::SetGlobalRule {
        download_limit_bps,
        upload_limit_bps,
    })?;
    if resp.ok {
        Ok(())
    } else {
        Err(resp
            .error
            .unwrap_or_else(|| "set_global_rule failed".to_string()))
    }
}

pub fn reset_all() -> Result<(), String> {
    let resp = send_request(&Request::ResetAll)?;
    if resp.ok {
        Ok(())
    } else {
        Err(resp.error.unwrap_or_else(|| "reset_all failed".to_string()))
    }
}

pub fn set_enabled(enabled: bool) -> Result<(), String> {
    let resp = send_request(&Request::SetEnabled { enabled })?;
    if resp.ok {
        Ok(())
    } else {
        Err(resp.error.unwrap_or_else(|| "set_enabled failed".to_string()))
    }
}

pub fn get_traffic_stats(
    range: StatsRange,
    app_key: Option<String>,
    top_n: Option<usize>,
) -> Result<TrafficStatsResponse, String> {
    let resp = send_request(&Request::GetTrafficStats {
        range,
        app_key,
        top_n,
    })?;
    if !resp.ok {
        return Err(resp.error.unwrap_or_else(|| "get_traffic_stats failed".to_string()));
    }
    resp.stats
        .ok_or_else(|| "missing stats in response".to_string())
}

pub fn clear_traffic_history(app_key: Option<String>) -> Result<(), String> {
    let resp = send_request(&Request::ClearTrafficHistory { app_key })?;
    if resp.ok {
        Ok(())
    } else {
        Err(resp
            .error
            .unwrap_or_else(|| "clear_traffic_history failed".to_string()))
    }
}

// ============================================================================
// Unprivileged Monitor-Only Fallback (global interface counters + 60s history)
// ============================================================================

pub struct LocalMonitor {
    primary_interface: String,
    prev_rx: Option<u64>,
    prev_tx: Option<u64>,
    session_rx: u64,
    session_tx: u64,
    history: VecDeque<SpeedPoint>,
}

impl LocalMonitor {
    pub fn new() -> Self {
        let mut history = VecDeque::with_capacity(HISTORY_LEN);
        for _ in 0..HISTORY_LEN {
            history.push_back(SpeedPoint {
                rx_bps: 0,
                tx_bps: 0,
            });
        }
        Self {
            primary_interface: "--".to_string(),
            prev_rx: None,
            prev_tx: None,
            session_rx: 0,
            session_tx: 0,
            history,
        }
    }

    pub fn sample_snapshot(&mut self) -> DaemonSnapshot {
        let (iface, rx, tx) = sample_global_if_bytes();
        let (drx, dtx) = match (self.prev_rx, self.prev_tx) {
            (Some(pr), Some(pt)) => (rx.saturating_sub(pr), tx.saturating_sub(pt)),
            _ => (0, 0),
        };
        self.prev_rx = Some(rx);
        self.prev_tx = Some(tx);
        self.primary_interface = iface;
        self.session_rx = self.session_rx.saturating_add(drx);
        self.session_tx = self.session_tx.saturating_add(dtx);
        if self.history.len() >= HISTORY_LEN {
            self.history.pop_front();
        }
        self.history.push_back(SpeedPoint {
            rx_bps: drx,
            tx_bps: dtx,
        });
        DaemonSnapshot {
            primary_interface: self.primary_interface.clone(),
            global_rx_bps: drx,
            global_tx_bps: dtx,
            session_rx_bytes: self.session_rx,
            session_tx_bytes: self.session_tx,
            shaper_enabled: false,
            shaper_available: false,
            history: self.history.iter().cloned().collect(),
            apps: Vec::new(),
            global_rule: None,
        }
    }
}

#[cfg(target_os = "windows")]
fn sample_global_if_bytes() -> (String, u64, u64) {
    unsafe {
        let mut dst: SOCKADDR_INET = zeroed();
        dst.Ipv4 = SOCKADDR_IN {
            sin_family: AF_INET,
            sin_port: 0,
            sin_addr: std::mem::transmute([8u8, 8, 8, 8]),
            sin_zero: [0; 8],
        };
        let mut best_route: MIB_IPFORWARD_ROW2 = zeroed();
        let mut best_src: SOCKADDR_INET = zeroed();
        let primary_idx = if GetBestRoute2(None, 0, None, &dst, 0, &mut best_route, &mut best_src)
            == ERROR_SUCCESS
        {
            Some(best_route.InterfaceIndex)
        } else {
            None
        };

        let mut table_ptr: *mut MIB_IF_TABLE2 = null_mut();
        if GetIfTable2(&mut table_ptr) != ERROR_SUCCESS || table_ptr.is_null() {
            return ("--".to_string(), 0, 0);
        }
        let table = &*table_ptr;
        let rows = std::slice::from_raw_parts(table.Table.as_ptr(), table.NumEntries as usize);
        let take_row = |row: &MIB_IF_ROW2| -> (String, u64, u64) {
            let end = row
                .Alias
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(row.Alias.len());
            (
                String::from_utf16_lossy(&row.Alias[..end]),
                row.InOctets,
                row.OutOctets,
            )
        };
        let mut chosen = primary_idx
            .and_then(|pidx| rows.iter().find(|r| r.InterfaceIndex == pidx))
            .map(take_row);
        if chosen.is_none() {
            for row in rows {
                if row.OperStatus != IfOperStatusUp {
                    continue;
                }
                if row.Type == IF_TYPE_SOFTWARE_LOOPBACK || row.Type == IF_TYPE_TUNNEL {
                    continue;
                }
                if row.Type == 6 || row.Type == IF_TYPE_IEEE80211 {
                    chosen = Some(take_row(row));
                    break;
                }
            }
        }
        FreeMibTable(table_ptr as *const std::ffi::c_void);
        chosen.unwrap_or_else(|| ("--".to_string(), 0, 0))
    }
}

#[cfg(not(target_os = "windows"))]
fn sample_global_if_bytes() -> (String, u64, u64) {
    ("--".to_string(), 0, 0)
}
