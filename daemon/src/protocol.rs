use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppRule {
    pub app_id: String,
    pub download_limit_bps: Option<u64>,
    pub upload_limit_bps: Option<u64>,
    pub blocked: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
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
        #[serde(default)]
        blocked: bool,
    },
    ResetAll,
    SetEnabled {
        enabled: bool,
    },
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Response {
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shaper_available: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snapshot: Option<DaemonSnapshot>,
}

impl Response {
    pub fn err(msg: impl Into<String>) -> Self {
        Self {
            ok: false,
            error: Some(msg.into()),
            version: None,
            shaper_available: None,
            enabled: None,
            snapshot: None,
        }
    }

    pub fn ok_simple() -> Self {
        Self {
            ok: true,
            error: None,
            version: None,
            shaper_available: None,
            enabled: None,
            snapshot: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_json_round_trip() {
        let cases = vec![
            Request::Ping,
            Request::GetSnapshot,
            Request::SetRule {
                app_id: "/Applications/Google Chrome.app".to_string(),
                download_limit_bps: Some(2_097_152),
                upload_limit_bps: None,
                blocked: false,
            },
            Request::ResetAll,
            Request::SetEnabled { enabled: true },
        ];
        for req in cases {
            let json = serde_json::to_string(&req).expect("serialize request");
            let parsed: Request = serde_json::from_str(&json).expect("deserialize request");
            let rejson = serde_json::to_string(&parsed).expect("reserialize request");
            assert_eq!(json, rejson);
        }
    }

    #[test]
    fn response_json_round_trip() {
        let resp = Response {
            ok: true,
            error: None,
            version: Some("0.1.0".to_string()),
            shaper_available: Some(true),
            enabled: Some(false),
            snapshot: None,
        };
        let json = serde_json::to_string(&resp).expect("serialize response");
        let parsed: Response = serde_json::from_str(&json).expect("deserialize response");
        assert!(parsed.ok);
        assert_eq!(parsed.version.as_deref(), Some("0.1.0"));
        assert_eq!(parsed.shaper_available, Some(true));
        assert_eq!(parsed.enabled, Some(false));
        assert!(parsed.snapshot.is_none());
    }
}
