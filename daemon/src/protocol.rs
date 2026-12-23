use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct GlobalRule {
    pub download_limit_bps: Option<u64>,
    pub upload_limit_bps: Option<u64>,
}

impl GlobalRule {
    pub fn has_limit(&self) -> bool {
        self.download_limit_bps.is_some() || self.upload_limit_bps.is_some()
    }
}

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
    #[serde(default)]
    pub global_rule: Option<GlobalRule>,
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

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct TrafficBucket {
    pub label: String,
    pub bucket_key: String,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AppStatsEntry {
    pub app_id: String,
    pub app_key: String,
    pub name: String,
    pub bundle_path: Option<String>,
    pub rx_bytes: u64,
    pub tx_bytes: u64,
    pub last_seen_unix_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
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
        #[serde(default)]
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stats: Option<TrafficStatsResponse>,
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
            stats: None,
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
            stats: None,
        }
    }

    pub fn ok_stats(stats: TrafficStatsResponse) -> Self {
        Self {
            ok: true,
            error: None,
            version: None,
            shaper_available: None,
            enabled: None,
            snapshot: None,
            stats: Some(stats),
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
            Request::SetGlobalRule {
                download_limit_bps: Some(10_000_000),
                upload_limit_bps: Some(2_000_000),
            },
            Request::SetGlobalRule {
                download_limit_bps: None,
                upload_limit_bps: None,
            },
            Request::ResetAll,
            Request::SetEnabled { enabled: true },
            Request::GetTrafficStats {
                range: StatsRange::Days7,
                app_key: Some("/Applications/Safari.app".to_string()),
                top_n: Some(50),
            },
            Request::GetTrafficStats {
                range: StatsRange::ThisMonth,
                app_key: None,
                top_n: None,
            },
            Request::GetTrafficStats {
                range: StatsRange::Months12,
                app_key: None,
                top_n: Some(100),
            },
            Request::GetTrafficStats {
                range: StatsRange::AllTime,
                app_key: Some("bin:curl".to_string()),
                top_n: None,
            },
            Request::ClearTrafficHistory { app_key: None },
            Request::ClearTrafficHistory {
                app_key: Some("system:other".to_string()),
            },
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
            stats: None,
        };
        let json = serde_json::to_string(&resp).expect("serialize response");
        let parsed: Response = serde_json::from_str(&json).expect("deserialize response");
        assert!(parsed.ok);
        assert_eq!(parsed.version.as_deref(), Some("0.1.0"));
        assert_eq!(parsed.shaper_available, Some(true));
        assert_eq!(parsed.enabled, Some(false));
        assert!(parsed.snapshot.is_none());
        assert!(parsed.stats.is_none());

        let stats_resp = Response::ok_stats(TrafficStatsResponse {
            range: StatsRange::Today,
            granularity: "hour".to_string(),
            selected_app_key: None,
            selected_app_name: None,
            total_rx_bytes: 1024,
            total_tx_bytes: 512,
            apps_total_rx_bytes: 1000,
            apps_total_tx_bytes: 500,
            buckets: vec![TrafficBucket {
                label: "09".to_string(),
                bucket_key: "2026-12-22T09".to_string(),
                rx_bytes: 1024,
                tx_bytes: 512,
            }],
            apps: vec![AppStatsEntry {
                app_id: "/Applications/Google Chrome.app".to_string(),
                app_key: "/Applications/Google Chrome.app".to_string(),
                name: "Google Chrome".to_string(),
                bundle_path: Some("/Applications/Google Chrome.app".to_string()),
                rx_bytes: 1000,
                tx_bytes: 500,
                last_seen_unix_ms: 12345,
            }],
        });
        let sjson = serde_json::to_string(&stats_resp).expect("serialize stats response");
        let sparsed: Response = serde_json::from_str(&sjson).expect("deserialize stats response");
        assert_eq!(sparsed.stats, stats_resp.stats);
    }

    #[test]
    fn daemon_snapshot_global_rule_serde_compat() {
        let legacy = r#"{
            "primary_interface": "en0",
            "global_rx_bps": 100,
            "global_tx_bps": 200,
            "session_rx_bytes": 300,
            "session_tx_bytes": 400,
            "shaper_enabled": true,
            "shaper_available": true,
            "history": [],
            "apps": []
        }"#;
        let parsed: DaemonSnapshot = serde_json::from_str(legacy).expect("parse legacy snapshot");
        assert_eq!(parsed.global_rule, None);

        let with_global = DaemonSnapshot {
            global_rule: Some(GlobalRule {
                download_limit_bps: Some(5_000_000),
                upload_limit_bps: None,
            }),
            ..parsed
        };
        let encoded = serde_json::to_string(&with_global).expect("encode snapshot");
        let decoded: DaemonSnapshot = serde_json::from_str(&encoded).expect("decode snapshot");
        assert_eq!(
            decoded.global_rule,
            Some(GlobalRule {
                download_limit_bps: Some(5_000_000),
                upload_limit_bps: None,
            })
        );
    }
}
