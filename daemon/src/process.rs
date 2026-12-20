use std::collections::HashMap;
use std::path::Path;

use crate::ffi;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppIdentity {
    pub app_id: String,
    pub name: String,
    pub bundle_path: Option<String>,
}

/// Resolves an executable path to its outermost `.app` bundle (so Chrome Helper,
/// Electron Renderer, XPC services inside an `.app` all merge into the parent App),
/// or falls back to `bin:<executable_name>` for CLI tools.
pub fn resolve_app_identity(exec_path: &str) -> Option<AppIdentity> {
    let trimmed = exec_path.trim();
    if trimmed.is_empty() {
        return None;
    }

    let path = Path::new(trimmed);
    let mut accumulated = String::new();
    for component in path.components() {
        let part = component.as_os_str().to_string_lossy();
        if part == "/" {
            accumulated.push('/');
            continue;
        }
        if !accumulated.ends_with('/') && !accumulated.is_empty() {
            accumulated.push('/');
        }
        accumulated.push_str(&part);

        if part.ends_with(".app") && part.len() > 4 {
            let app_name = part.trim_end_matches(".app").to_string();
            return Some(AppIdentity {
                app_id: accumulated.clone(),
                name: app_name,
                bundle_path: Some(accumulated),
            });
        }
    }

    let file_name = path.file_name()?.to_string_lossy().into_owned();
    if file_name.is_empty() {
        return None;
    }

    Some(AppIdentity {
        app_id: format!("bin:{file_name}"),
        name: file_name,
        bundle_path: None,
    })
}

pub fn resolve_pid_identity(pid: i32, nettop_name: Option<&str>) -> Option<AppIdentity> {
    if let Some(path) = ffi::pid_path(pid) {
        if let Some(id) = resolve_app_identity(&path) {
            return Some(id);
        }
    }
    if let Some(name) = nettop_name {
        let clean = name.trim();
        if !clean.is_empty() {
            return Some(AppIdentity {
                app_id: format!("bin:{clean}"),
                name: clean.to_string(),
                bundle_path: None,
            });
        }
    }
    None
}

/// Verifies that `pid` is currently alive and its executable path still resolves to
/// `expected_app_id`, preventing stale or recycled PIDs from matching unrelated processes.
pub fn pid_belongs_to_app(pid: i32, expected_app_id: &str) -> bool {
    if pid <= 0 || expected_app_id.is_empty() {
        return false;
    }
    let Some(path) = ffi::pid_path(pid) else {
        return false;
    };
    let Some(ident) = resolve_app_identity(&path) else {
        return false;
    };
    ident.app_id == expected_app_id
}

/// Scans all running processes and returns a map of `app_id -> Vec<pid>`,
/// ensuring ruled apps with newly spawned PIDs are discovered even when idle.
pub fn snapshot_running_app_pids() -> HashMap<String, (AppIdentity, Vec<i32>)> {
    let mut map: HashMap<String, (AppIdentity, Vec<i32>)> = HashMap::new();
    for pid in ffi::list_pids() {
        if let Some(path) = ffi::pid_path(pid) {
            if let Some(ident) = resolve_app_identity(&path) {
                let entry = map
                    .entry(ident.app_id.clone())
                    .or_insert_with(|| (ident, Vec::new()));
                entry.1.push(pid);
            }
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_nested_helper_into_outermost_app_bundle() {
        let helper = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Framework.framework/Versions/130.0.6723.92/Helpers/Google Chrome Helper (Renderer).app/Contents/MacOS/Google Chrome Helper (Renderer)";
        let ident = resolve_app_identity(helper).expect("should resolve");
        assert_eq!(ident.app_id, "/Applications/Google Chrome.app");
        assert_eq!(ident.name, "Google Chrome");
        assert_eq!(
            ident.bundle_path.as_deref(),
            Some("/Applications/Google Chrome.app")
        );
    }

    #[test]
    fn resolves_cli_binary_without_app_bundle() {
        let ident = resolve_app_identity("/usr/bin/curl").expect("should resolve");
        assert_eq!(ident.app_id, "bin:curl");
        assert_eq!(ident.name, "curl");
        assert_eq!(ident.bundle_path, None);
    }

    #[test]
    fn ignores_empty_path() {
        assert_eq!(resolve_app_identity("   "), None);
    }
}
