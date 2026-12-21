use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::mem::zeroed;
use std::ptr::null_mut;

use windows::core::{PCWSTR, PWSTR};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::WindowsFilteringPlatform::{
    FwpmEngineClose0, FwpmEngineOpen0, FwpmFilterAdd0, FwpmFilterDeleteById0, FwpmFreeMemory0,
    FwpmGetAppIdFromFileName0, FwpmTransactionAbort0, FwpmTransactionBegin0,
    FwpmTransactionCommit0, FWP_ACTION_BLOCK, FWP_BYTE_BLOB, FWP_BYTE_BLOB_TYPE,
    FWP_CONDITION_VALUE0, FWP_CONDITION_VALUE0_0, FWP_EMPTY, FWP_MATCH_EQUAL,
    FWPM_CONDITION_ALE_APP_ID, FWPM_FILTER0, FWPM_FILTER_CONDITION0,
    FWPM_LAYER_ALE_AUTH_CONNECT_V4, FWPM_LAYER_ALE_AUTH_CONNECT_V6,
    FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4, FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6, FWPM_SESSION0,
    FWPM_SESSION_FLAG_DYNAMIC,
};

use crate::process::{app_id_key, normalize_app_id};

const RPC_C_AUTHN_WINNT: u32 = 10;

fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub struct WfpBlocker {
    engine: Option<HANDLE>,
    /// lowercase normalized app_id -> 4 WFP filter IDs
    blocked_filters: HashMap<String, Vec<u64>>,
}

unsafe impl Send for WfpBlocker {}

impl WfpBlocker {
    pub fn open() -> Result<Self, String> {
        unsafe {
            let mut session: FWPM_SESSION0 = zeroed();
            session.flags = FWPM_SESSION_FLAG_DYNAMIC;
            let mut engine = HANDLE::default();
            let rc = FwpmEngineOpen0(None, RPC_C_AUTHN_WINNT, None, Some(&session), &mut engine);
            if rc != 0 {
                return Err(format!("FwpmEngineOpen0 failed: 0x{rc:08x}"));
            }
            Ok(Self {
                engine: Some(engine),
                blocked_filters: HashMap::new(),
            })
        }
    }

    pub fn sync_blocked_apps(&mut self, blocked_paths: &[String]) {
        let Some(engine) = self.engine else {
            return;
        };

        let mut desired: HashMap<String, String> = HashMap::new();
        for p in blocked_paths {
            let norm = normalize_app_id(p);
            if !norm.is_empty() {
                desired.insert(app_id_key(&norm), norm);
            }
        }

        let to_remove: Vec<String> = self
            .blocked_filters
            .keys()
            .filter(|k| !desired.contains_key(*k))
            .cloned()
            .collect();

        let to_add: Vec<(String, String)> = desired
            .into_iter()
            .filter(|(k, _)| !self.blocked_filters.contains_key(k))
            .collect();

        if to_remove.is_empty() && to_add.is_empty() {
            return;
        }

        unsafe {
            let rc = FwpmTransactionBegin0(engine, 0);
            if rc != 0 {
                eprintln!("nnshaperd wfp: FwpmTransactionBegin0 failed: 0x{rc:08x}");
                return;
            }

            let mut removed_keys = HashSet::new();
            for key in &to_remove {
                if let Some(ids) = self.blocked_filters.get(key) {
                    for &fid in ids {
                        let del_rc = FwpmFilterDeleteById0(engine, fid);
                        if del_rc != 0 {
                            eprintln!(
                                "nnshaperd wfp: delete filter {fid} failed: 0x{del_rc:08x}"
                            );
                        }
                    }
                    removed_keys.insert(key.clone());
                }
            }

            let layers = [
                ("CONNECT_V4", FWPM_LAYER_ALE_AUTH_CONNECT_V4),
                ("CONNECT_V6", FWPM_LAYER_ALE_AUTH_CONNECT_V6),
                ("RECV_ACCEPT_V4", FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V4),
                ("RECV_ACCEPT_V6", FWPM_LAYER_ALE_AUTH_RECV_ACCEPT_V6),
            ];

            let mut added_entries: Vec<(String, Vec<u64>)> = Vec::new();
            let mut fatal = false;

            for (key, path) in &to_add {
                let path_w = to_wide_null(path);
                let mut app_id_ptr: *mut FWP_BYTE_BLOB = null_mut();
                let rc = FwpmGetAppIdFromFileName0(PCWSTR(path_w.as_ptr()), &mut app_id_ptr);
                if rc != 0 || app_id_ptr.is_null() {
                    // Offline or removed executable path: warn and skip without aborting other rules.
                    eprintln!(
                        "nnshaperd wfp: FwpmGetAppIdFromFileName0 skipped '{path}': 0x{rc:08x}"
                    );
                    continue;
                }

                let mut filter_ids = Vec::with_capacity(layers.len());
                let mut ok_app = true;
                for (label, layer_key) in layers {
                    let name_w = to_wide_null(&format!("nnShaper Block {label} {path}"));
                    let mut cond: FWPM_FILTER_CONDITION0 = zeroed();
                    cond.fieldKey = FWPM_CONDITION_ALE_APP_ID;
                    cond.matchType = FWP_MATCH_EQUAL;
                    cond.conditionValue = FWP_CONDITION_VALUE0 {
                        r#type: FWP_BYTE_BLOB_TYPE,
                        Anonymous: FWP_CONDITION_VALUE0_0 {
                            byteBlob: app_id_ptr,
                        },
                    };

                    let mut filter: FWPM_FILTER0 = zeroed();
                    filter.displayData.name = PWSTR(name_w.as_ptr() as *mut u16);
                    filter.layerKey = layer_key;
                    filter.action.r#type = FWP_ACTION_BLOCK;
                    filter.numFilterConditions = 1;
                    filter.filterCondition = &mut cond;
                    filter.weight.r#type = FWP_EMPTY;

                    let mut filter_id = 0u64;
                    let add_rc = FwpmFilterAdd0(engine, &filter, None, Some(&mut filter_id));
                    if add_rc != 0 {
                        eprintln!(
                            "nnshaperd wfp: FwpmFilterAdd0({label}, '{path}') failed: 0x{add_rc:08x}"
                        );
                        ok_app = false;
                        fatal = true;
                        break;
                    }
                    filter_ids.push(filter_id);
                }

                FwpmFreeMemory0(&mut (app_id_ptr as *mut c_void));
                if ok_app {
                    added_entries.push((key.clone(), filter_ids));
                } else {
                    break;
                }
            }

            if fatal {
                let _ = FwpmTransactionAbort0(engine);
                return;
            }

            let commit_rc = FwpmTransactionCommit0(engine);
            if commit_rc != 0 {
                eprintln!("nnshaperd wfp: FwpmTransactionCommit0 failed: 0x{commit_rc:08x}");
                return;
            }

            for key in removed_keys {
                self.blocked_filters.remove(&key);
            }
            for (key, ids) in added_entries {
                self.blocked_filters.insert(key, ids);
            }
        }
    }

    pub fn close(&mut self) {
        if let Some(engine) = self.engine.take() {
            unsafe {
                let _ = FwpmEngineClose0(engine);
            }
            self.blocked_filters.clear();
        }
    }
}

impl Drop for WfpBlocker {
    fn drop(&mut self) {
        self.close();
    }
}
