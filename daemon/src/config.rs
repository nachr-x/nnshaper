use std::fs;
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::protocol::{AppRule, GlobalRule};
use crate::shaper::ShaperEngine;

#[cfg(target_os = "macos")]
pub const DEFAULT_STATE_PATH: &str = "/Library/Application Support/nnShaper/state.json";
#[cfg(target_os = "windows")]
pub const DEFAULT_STATE_PATH: &str = r"C:\ProgramData\nnShaper\state.json";
#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub const DEFAULT_STATE_PATH: &str = "state.json";
pub const STATE_SCHEMA_VERSION: u32 = 1;

static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

fn default_version() -> u32 {
    STATE_SCHEMA_VERSION
}

fn default_enabled() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct PersistedState {
    #[serde(default = "default_version")]
    pub version: u32,
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    #[serde(default)]
    pub rules: Vec<AppRule>,
    #[serde(default)]
    pub global_rule: Option<GlobalRule>,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            version: STATE_SCHEMA_VERSION,
            enabled: true,
            rules: Vec::new(),
            global_rule: None,
        }
    }
}

pub struct StateStore {
    path: Option<PathBuf>,
    write_lock: Mutex<()>,
}

impl StateStore {
    pub fn new(path: Option<PathBuf>) -> Self {
        Self {
            path,
            write_lock: Mutex::new(()),
        }
    }

    pub fn path_display(&self) -> String {
        self.path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "disabled".to_string())
    }

    pub fn load(&self) -> Option<PersistedState> {
        let path = self.path.as_ref()?;
        load_state(path)
    }

    /// Snapshot shaper state under the shaper lock, then write atomically outside it
    /// so disk I/O never blocks the 250ms sync loop or GetSnapshot queries.
    pub fn persist_latest(&self, shaper: &Arc<Mutex<ShaperEngine>>) {
        let Some(path) = self.path.as_ref() else {
            return;
        };

        let _write_guard = match self.write_lock.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };

        let snapshot = match shaper.lock() {
            Ok(guard) => guard.export_state(),
            Err(err) => {
                eprintln!("nnshaperd state persist skipped (shaper lock poisoned): {err}");
                return;
            }
        };

        if let Err(err) = save_state_atomic(path, &snapshot) {
            eprintln!("nnshaperd failed to save state to {}: {err}", path.display());
        }
    }
}

pub fn load_state(path: &Path) -> Option<PersistedState> {
    if !path.exists() {
        return None;
    }

    let raw = match fs::read_to_string(path) {
        Ok(content) => content,
        Err(err) => {
            eprintln!("nnshaperd failed to read state {}: {err}", path.display());
            return None;
        }
    };

    match serde_json::from_str::<PersistedState>(&raw) {
        Ok(state) => {
            eprintln!(
                "nnshaperd loaded {} persisted rule(s) (enabled={}) from {}",
                state.rules.len(),
                state.enabled,
                path.display()
            );
            Some(state)
        }
        Err(err) => {
            let ts = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let backup_name = match path.file_name().and_then(|n| n.to_str()) {
                Some(name) => format!("{name}.corrupt.{ts}"),
                None => format!("state.json.corrupt.{ts}"),
            };
            let backup_path = path.with_file_name(backup_name);
            if let Err(rename_err) = fs::rename(path, &backup_path) {
                eprintln!(
                    "nnshaperd corrupt state {} ({err}); failed to rename backup: {rename_err}",
                    path.display()
                );
            } else {
                eprintln!(
                    "nnshaperd corrupt state {} ({err}); backed up to {} and starting clean",
                    path.display(),
                    backup_path.display()
                );
            }
            None
        }
    }
}

pub fn save_state_atomic(path: &Path, state: &PersistedState) -> std::io::Result<()> {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    if !parent.as_os_str().is_empty() {
        fs::create_dir_all(parent)?;
    }

    let mut payload = serde_json::to_string_pretty(state)
        .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
    payload.push('\n');

    let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
    let tmp_name = format!(".state.json.tmp.{}.{}", std::process::id(), seq);
    let tmp_path = parent.join(tmp_name);

    let write_res = (|| -> std::io::Result<()> {
        let mut file = fs::File::create(&tmp_path)?;
        file.write_all(payload.as_bytes())?;
        file.sync_all()?;
        #[cfg(unix)]
        fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o644))?;
        drop(file);
        #[cfg(windows)]
        if path.exists() {
            let _ = fs::remove_file(path);
        }
        fs::rename(&tmp_path, path)?;
        Ok(())
    })();

    if write_res.is_err() {
        let _ = fs::remove_file(&tmp_path);
    }
    write_res
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(label: &str) -> PathBuf {
        let seq = TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "nnshaper_cfg_test_{}_{}_{}",
            label,
            std::process::id(),
            seq
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create temp test dir");
        dir
    }

    #[test]
    fn save_and_load_roundtrip() {
        let dir = temp_dir("roundtrip");
        let path = dir.join("state.json");

        let state = PersistedState {
            version: STATE_SCHEMA_VERSION,
            enabled: false,
            rules: vec![
                AppRule {
                    app_id: "/Applications/Google Chrome.app".to_string(),
                    download_limit_bps: Some(12_500_000),
                    upload_limit_bps: None,
                    blocked: false,
                },
                AppRule {
                    app_id: "bin:curl".to_string(),
                    download_limit_bps: None,
                    upload_limit_bps: Some(256_000),
                    blocked: true,
                },
            ],
            global_rule: Some(GlobalRule {
                download_limit_bps: Some(20_000_000),
                upload_limit_bps: Some(5_000_000),
            }),
        };

        save_state_atomic(&path, &state).expect("save_state_atomic");
        let loaded = load_state(&path).expect("load_state should return Some");
        assert_eq!(loaded, state);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_missing_returns_none() {
        let dir = temp_dir("missing");
        let path = dir.join("does_not_exist.json");
        assert!(load_state(&path).is_none());
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn load_corrupt_json_backs_up_and_returns_none() {
        let dir = temp_dir("corrupt");
        let path = dir.join("state.json");
        let raw_bad = "{not valid json!!!";
        fs::write(&path, raw_bad).expect("write corrupt file");

        assert!(load_state(&path).is_none());
        assert!(!path.exists(), "original corrupt path should be moved away");

        let backups: Vec<PathBuf> = fs::read_dir(&dir)
            .expect("read_dir")
            .filter_map(|e| e.ok().map(|ent| ent.path()))
            .filter(|p| {
                p.file_name()
                    .and_then(|n| n.to_str())
                    .map(|n| n.starts_with("state.json.corrupt."))
                    .unwrap_or(false)
            })
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read_to_string(&backups[0]).unwrap(), raw_bad);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn shaper_apply_persisted_state_sanitizes_and_clamps() {
        let mut engine = ShaperEngine::new(true);
        let state = PersistedState {
            version: STATE_SCHEMA_VERSION,
            enabled: false,
            rules: vec![
                AppRule {
                    app_id: "   ".to_string(),
                    download_limit_bps: Some(1_000_000),
                    upload_limit_bps: None,
                    blocked: false,
                },
                AppRule {
                    app_id: "bin:noop".to_string(),
                    download_limit_bps: None,
                    upload_limit_bps: None,
                    blocked: false,
                },
                AppRule {
                    app_id: "bin:iperf3".to_string(),
                    download_limit_bps: Some(5_000_000_000),
                    upload_limit_bps: None,
                    blocked: false,
                },
            ],
            global_rule: Some(GlobalRule {
                download_limit_bps: Some(5_000_000_000),
                upload_limit_bps: None,
            }),
        };

        engine.apply_persisted_state(state);
        assert!(!engine.enabled);
        assert_eq!(engine.rules.len(), 1);
        let clamped = engine.rules.get("bin:iperf3").expect("valid rule kept");
        assert_eq!(clamped.download_limit_bps, Some(262_500_000));
        assert_eq!(
            engine.global_rule,
            Some(GlobalRule {
                download_limit_bps: Some(262_500_000),
                upload_limit_bps: None,
            })
        );
    }

    #[test]
    fn load_legacy_state_without_global_rule_defaults_to_none() {
        let dir = temp_dir("legacy");
        let path = dir.join("state.json");
        let raw = r#"{"version":1,"enabled":true,"rules":[]}"#;
        fs::write(&path, raw).expect("write legacy state");

        let loaded = load_state(&path).expect("load legacy state");
        assert_eq!(loaded.global_rule, None);
        assert!(loaded.enabled);
        assert!(loaded.rules.is_empty());

        let _ = fs::remove_dir_all(&dir);
    }
}
