use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use nnshaperd::process::{resolve_app_identity, snapshot_running_app_pids};
use nnshaperd::protocol::DaemonSnapshot;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedTarget {
    pub app_id: String,
    pub name: String,
}

pub fn resolve_target(
    target: &str,
    force_bin: bool,
    snapshot: &DaemonSnapshot,
) -> Result<ResolvedTarget, String> {
    let candidates = collect_candidates(snapshot);
    let path_match = if !force_bin {
        find_executable_in_path(target.trim())
    } else {
        None
    };
    resolve_target_with_candidates_and_path(target, force_bin, &candidates, path_match)
}

pub fn find_executable_in_path(name: &str) -> Option<ResolvedTarget> {
    if name.is_empty() || name.contains('/') {
        return None;
    }
    let path_os = env::var_os("PATH")?;
    let name_lower = name.to_ascii_lowercase();
    for dir in env::split_paths(&path_os) {
        let candidate = dir.join(name);
        let Ok(meta) = fs::metadata(&candidate) else {
            continue;
        };
        if !meta.is_file() || (meta.permissions().mode() & 0o111) == 0 {
            continue;
        }
        // Resolve exact on-disk casing (APFS is typically case-insensitive).
        let real_name = fs::read_dir(&dir)
            .ok()
            .and_then(|entries| {
                entries.flatten().find_map(|entry| {
                    let fname = entry.file_name().to_string_lossy().into_owned();
                    if fname.to_ascii_lowercase() == name_lower {
                        Some(fname)
                    } else {
                        None
                    }
                })
            })
            .unwrap_or_else(|| name.to_string());
        return Some(ResolvedTarget {
            app_id: format!("bin:{real_name}"),
            name: real_name,
        });
    }
    None
}

fn collect_candidates(snapshot: &DaemonSnapshot) -> Vec<ResolvedTarget> {
    let mut map: BTreeMap<String, String> = BTreeMap::new();

    // 1. Live snapshot apps
    for app in &snapshot.apps {
        map.entry(app.app_id.clone())
            .or_insert_with(|| app.name.clone());
    }

    // 2. All currently running apps/binaries (catches idle processes)
    for (app_id, (ident, _)) in snapshot_running_app_pids() {
        map.entry(app_id).or_insert(ident.name);
    }

    // 3. Installed .app bundles in standard macOS directories (1-level scan)
    let mut dirs = vec![
        "/Applications".to_string(),
        "/System/Applications".to_string(),
        "/System/Applications/Utilities".to_string(),
    ];
    if let Ok(home) = env::var("HOME") {
        dirs.push(format!("{home}/Applications"));
    }

    for dir in dirs {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Some(file_name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if file_name.ends_with(".app") && file_name.len() > 4 {
                let app_id = path.to_string_lossy().into_owned();
                let name = file_name.trim_end_matches(".app").to_string();
                map.entry(app_id).or_insert(name);
            }
        }
    }

    map.into_iter()
        .map(|(app_id, name)| ResolvedTarget { app_id, name })
        .collect()
}

#[cfg(test)]
pub fn resolve_target_with_candidates(
    target: &str,
    force_bin: bool,
    candidates: &[ResolvedTarget],
) -> Result<ResolvedTarget, String> {
    resolve_target_with_candidates_and_path(target, force_bin, candidates, None)
}

pub fn resolve_target_with_candidates_and_path(
    target: &str,
    force_bin: bool,
    candidates: &[ResolvedTarget],
    path_match: Option<ResolvedTarget>,
) -> Result<ResolvedTarget, String> {
    let trimmed = target.trim();
    if trimmed.is_empty() {
        return Err("Target application cannot be empty.".to_string());
    }

    // Step 0: --bin override
    if force_bin {
        let name = trimmed.strip_prefix("bin:").unwrap_or(trimmed).trim();
        if name.is_empty() {
            return Err("Binary name cannot be empty.".to_string());
        }
        return Ok(ResolvedTarget {
            app_id: format!("bin:{name}"),
            name: name.to_string(),
        });
    }

    // Step 1a: Explicit bin:<name>
    if let Some(rest) = trimmed.strip_prefix("bin:") {
        let name = rest.trim();
        if name.is_empty() {
            return Err("Binary name after 'bin:' cannot be empty.".to_string());
        }
        return Ok(ResolvedTarget {
            app_id: format!("bin:{name}"),
            name: name.to_string(),
        });
    }

    // Step 1b: Explicit absolute or ~/ path
    if trimmed.starts_with('/') || trimmed.starts_with("~/") {
        let expanded = expand_tilde(trimmed);
        let normalized = expanded.trim_end_matches('/');
        let normalized = if normalized.is_empty() { "/" } else { normalized };
        let ident = resolve_app_identity(normalized)
            .ok_or_else(|| format!("Could not resolve application identity from '{trimmed}'."))?;
        return Ok(ResolvedTarget {
            app_id: ident.app_id,
            name: ident.name,
        });
    }

    // Step 1c: Bare "<Name>.app" (no slash)
    if trimmed.ends_with(".app") && trimmed.len() > 4 {
        let lower = trimmed.to_ascii_lowercase();
        let matches: Vec<&ResolvedTarget> = candidates
            .iter()
            .filter(|c| {
                Path::new(&c.app_id)
                    .file_name()
                    .and_then(|s| s.to_str())
                    .map(|f| f.to_ascii_lowercase() == lower)
                    .unwrap_or(false)
            })
            .collect();
        if matches.len() == 1 {
            return Ok(matches[0].clone());
        }
        if matches.len() > 1 {
            return Err(format_ambiguity_error(trimmed, &matches));
        }
        if let Some(found) = find_app_bundle_in_standard_dirs(trimmed) {
            return Ok(found);
        }
    }

    // Step 2a: Exact match (case-insensitive) on app_id, name, or bin:<target>
    let target_lower = trimmed.to_ascii_lowercase();
    let bin_lower = format!("bin:{target_lower}");
    let exact: Vec<&ResolvedTarget> = candidates
        .iter()
        .filter(|c| {
            let id_lower = c.app_id.to_ascii_lowercase();
            let name_lower = c.name.to_ascii_lowercase();
            id_lower == target_lower || name_lower == target_lower || id_lower == bin_lower
        })
        .collect();

    if exact.len() == 1 {
        return Ok(exact[0].clone());
    }
    if exact.len() > 1 {
        return Err(format_ambiguity_error(trimmed, &exact));
    }

    // Step 2b: Exact executable match in $PATH (preferred over fuzzy .app substring)
    if let Some(found) = path_match {
        return Ok(found);
    }

    // Step 2c: Unique substring match (case-insensitive) on name
    let partial: Vec<&ResolvedTarget> = candidates
        .iter()
        .filter(|c| c.name.to_ascii_lowercase().contains(&target_lower))
        .collect();

    if partial.len() == 1 {
        return Ok(partial[0].clone());
    }
    if partial.len() > 1 {
        return Err(format_ambiguity_error(trimmed, &partial));
    }

    Err(format!(
        "No matching app or executable found for '{trimmed}'.\n\
         Tip: check the spelling, pass a full .app or executable path, or use '--bin {trimmed}' for custom binaries."
    ))
}

fn expand_tilde(path: &str) -> String {
    if let Some(rest) = path.strip_prefix("~/") {
        if let Ok(home) = env::var("HOME") {
            return format!("{home}/{rest}");
        }
    }
    path.to_string()
}

fn find_app_bundle_in_standard_dirs(bundle_name: &str) -> Option<ResolvedTarget> {
    let mut dirs = vec![
        "/Applications".to_string(),
        "/System/Applications".to_string(),
    ];
    if let Ok(home) = env::var("HOME") {
        dirs.push(format!("{home}/Applications"));
    }
    for dir in dirs {
        let candidate = Path::new(&dir).join(bundle_name);
        if candidate.exists() {
            let app_id = candidate.to_string_lossy().into_owned();
            let name = bundle_name.trim_end_matches(".app").to_string();
            return Some(ResolvedTarget { app_id, name });
        }
    }
    None
}

fn format_ambiguity_error(query: &str, matches: &[&ResolvedTarget]) -> String {
    let mut msg = format!(
        "Ambiguous target '{query}' matched {} apps:\n",
        matches.len()
    );
    for m in matches {
        msg.push_str(&format!("  - {} ({})\n", m.name, m.app_id));
    }
    msg.push_str("Please specify a more specific name or the exact app_id/path.");
    msg
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_candidates() -> Vec<ResolvedTarget> {
        vec![
            ResolvedTarget {
                app_id: "/Applications/Google Chrome.app".to_string(),
                name: "Google Chrome".to_string(),
            },
            ResolvedTarget {
                app_id: "/Applications/Google Chrome Canary.app".to_string(),
                name: "Google Chrome Canary".to_string(),
            },
            ResolvedTarget {
                app_id: "/Applications/DoubaoIme.app".to_string(),
                name: "DoubaoIme".to_string(),
            },
            ResolvedTarget {
                app_id: "bin:curl".to_string(),
                name: "curl".to_string(),
            },
            ResolvedTarget {
                app_id: "/Applications/Dup.app".to_string(),
                name: "Dup".to_string(),
            },
            ResolvedTarget {
                app_id: "/Users/test/Applications/Dup.app".to_string(),
                name: "Dup".to_string(),
            },
        ]
    }

    #[test]
    fn resolves_explicit_bin_and_force_bin() {
        let c = sample_candidates();
        assert_eq!(
            resolve_target_with_candidates("bin:wget", false, &c),
            Ok(ResolvedTarget {
                app_id: "bin:wget".to_string(),
                name: "wget".to_string(),
            })
        );
        assert_eq!(
            resolve_target_with_candidates("wget", true, &c),
            Ok(ResolvedTarget {
                app_id: "bin:wget".to_string(),
                name: "wget".to_string(),
            })
        );
        assert_eq!(
            resolve_target_with_candidates("bin:wget", true, &c),
            Ok(ResolvedTarget {
                app_id: "bin:wget".to_string(),
                name: "wget".to_string(),
            })
        );
        assert!(resolve_target_with_candidates("bin:   ", false, &c).is_err());
    }

    #[test]
    fn resolves_app_path_and_nested_helper_path() {
        let c = sample_candidates();
        let helper = "/Applications/Google Chrome.app/Contents/Frameworks/Google Chrome Helper.app/Contents/MacOS/Google Chrome Helper";
        assert_eq!(
            resolve_target_with_candidates(helper, false, &c),
            Ok(ResolvedTarget {
                app_id: "/Applications/Google Chrome.app".to_string(),
                name: "Google Chrome".to_string(),
            })
        );
        assert_eq!(
            resolve_target_with_candidates("/Applications/Foo.app/", false, &c),
            Ok(ResolvedTarget {
                app_id: "/Applications/Foo.app".to_string(),
                name: "Foo".to_string(),
            })
        );
    }

    #[test]
    fn prefers_exact_match_case_insensitive_over_substring() {
        let c = sample_candidates();
        assert_eq!(
            resolve_target_with_candidates("google chrome", false, &c),
            Ok(ResolvedTarget {
                app_id: "/Applications/Google Chrome.app".to_string(),
                name: "Google Chrome".to_string(),
            })
        );
        assert_eq!(
            resolve_target_with_candidates("CURL", false, &c),
            Ok(ResolvedTarget {
                app_id: "bin:curl".to_string(),
                name: "curl".to_string(),
            })
        );
    }

    #[test]
    fn resolves_unique_substring() {
        let c = sample_candidates();
        assert_eq!(
            resolve_target_with_candidates("doubao", false, &c),
            Ok(ResolvedTarget {
                app_id: "/Applications/DoubaoIme.app".to_string(),
                name: "DoubaoIme".to_string(),
            })
        );
        assert_eq!(
            resolve_target_with_candidates("canary", false, &c),
            Ok(ResolvedTarget {
                app_id: "/Applications/Google Chrome Canary.app".to_string(),
                name: "Google Chrome Canary".to_string(),
            })
        );
    }

    #[test]
    fn rejects_ambiguous_matches_with_candidates() {
        let c = sample_candidates();
        let err = resolve_target_with_candidates("chrome", false, &c).unwrap_err();
        assert!(err.contains("Ambiguous target 'chrome'"));
        assert!(err.contains("/Applications/Google Chrome.app"));
        assert!(err.contains("/Applications/Google Chrome Canary.app"));

        let err2 = resolve_target_with_candidates("Dup", false, &c).unwrap_err();
        assert!(err2.contains("/Applications/Dup.app"));
        assert!(err2.contains("/Users/test/Applications/Dup.app"));
    }

    #[test]
    fn returns_helpful_error_when_not_found() {
        let c = sample_candidates();
        let err = resolve_target_with_candidates("nonexistenttool", false, &c).unwrap_err();
        assert!(err.contains("No matching app or executable found"));
        assert!(err.contains("--bin nonexistenttool"));
    }

    #[test]
    fn path_match_resolves_offline_cli_and_beats_substring() {
        let c = vec![
            ResolvedTarget {
                app_id: "/Applications/GitHub Desktop.app".to_string(),
                name: "GitHub Desktop".to_string(),
            },
            ResolvedTarget {
                app_id: "/System/Applications/Mail.app".to_string(),
                name: "Mail".to_string(),
            },
        ];

        // Exact $PATH match beats fuzzy substring ("GitHub Desktop")
        let git_match = ResolvedTarget {
            app_id: "bin:git".to_string(),
            name: "git".to_string(),
        };
        assert_eq!(
            resolve_target_with_candidates_and_path("git", false, &c, Some(git_match.clone())),
            Ok(git_match)
        );

        // Exact .app match still takes precedence over $PATH match ("Mail.app" > /usr/bin/mail)
        let mail_bin = ResolvedTarget {
            app_id: "bin:mail".to_string(),
            name: "mail".to_string(),
        };
        assert_eq!(
            resolve_target_with_candidates_and_path("mail", false, &c, Some(mail_bin)),
            Ok(ResolvedTarget {
                app_id: "/System/Applications/Mail.app".to_string(),
                name: "Mail".to_string(),
            })
        );
    }

    #[test]
    fn finds_real_executable_in_path() {
        let found = find_executable_in_path("sh").expect("sh should be in PATH");
        assert_eq!(
            found,
            ResolvedTarget {
                app_id: "bin:sh".to_string(),
                name: "sh".to_string(),
            }
        );
        assert_eq!(find_executable_in_path("definitely_no_such_bin_xyz"), None);
        assert_eq!(find_executable_in_path("/bin/sh"), None);
    }
}
