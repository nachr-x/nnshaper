use serde::Serialize;

use nnshaperd::protocol::{AppRule, AppTrafficEntry, DaemonSnapshot, GlobalRule};

use crate::rate::{format_bytes, format_rate, format_rate_dual, DisplayUnit};
use crate::resolve::ResolvedTarget;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MutationKind {
    Limit,
    Unlimit,
    Block,
    Unblock,
    Clear,
}

#[derive(Serialize)]
struct RuleEchoJson<'a> {
    ok: bool,
    app_id: &'a str,
    name: &'a str,
    rule: Option<&'a AppRule>,
    running: bool,
    pids_count: usize,
    shaper_enabled: bool,
    shaper_available: bool,
}

#[derive(Serialize)]
struct StatusJson<'a> {
    ok: bool,
    daemon_version: Option<&'a str>,
    primary_interface: &'a str,
    shaper_enabled: bool,
    shaper_available: bool,
    global_rx_bps: u64,
    global_tx_bps: u64,
    session_rx_bytes: u64,
    session_tx_bytes: u64,
    apps_count: usize,
    limited_count: usize,
    blocked_count: usize,
    global_rule: Option<&'a GlobalRule>,
}

#[derive(Serialize)]
struct GlobalRuleEchoJson<'a> {
    ok: bool,
    global_rule: Option<&'a GlobalRule>,
    shaper_enabled: bool,
    shaper_available: bool,
}

#[derive(Serialize)]
struct AppsListJson<'a> {
    ok: bool,
    apps: Vec<&'a AppTrafficEntry>,
}

#[derive(Serialize)]
struct SimpleOkJson<'a> {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    action: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    enabled: Option<bool>,
}

pub fn print_rule_echo(
    kind: MutationKind,
    target: &ResolvedTarget,
    snapshot: &DaemonSnapshot,
    json: bool,
    quiet: bool,
) {
    let entry = snapshot.apps.iter().find(|a| a.app_id == target.app_id);
    let rule = entry.and_then(|e| e.rule.as_ref());
    let pids_count = entry.map(|e| e.pids.len()).unwrap_or(0);
    let running = pids_count > 0;
    let display_name = entry.map(|e| e.name.as_str()).unwrap_or(&target.name);

    if json {
        if !quiet {
            let payload = RuleEchoJson {
                ok: true,
                app_id: &target.app_id,
                name: display_name,
                rule,
                running,
                pids_count,
                shaper_enabled: snapshot.shaper_enabled,
                shaper_available: snapshot.shaper_available,
            };
            if let Ok(s) = serde_json::to_string(&payload) {
                println!("{s}");
            }
        }
        return;
    }

    if !quiet {
        let status = if pids_count == 1 {
            "Active (1 PID)".to_string()
        } else if pids_count > 1 {
            format!("Active ({pids_count} PIDs)")
        } else {
            "Preset (not running)".to_string()
        };

        println!("✓ {} ({})", display_name, target.app_id);
        match rule {
            None => {
                println!("  Rule cleared (no limits, not blocked)");
            }
            Some(r) if r.blocked => {
                let down = r.download_limit_bps.map(format_rate_dual);
                let up = r.upload_limit_bps.map(format_rate_dual);
                if down.is_some() || up.is_some() {
                    let down_s = down.unwrap_or_else(|| "Unlimited".to_string());
                    let up_s = up.unwrap_or_else(|| "Unlimited".to_string());
                    println!("  Blocked (limits preserved: Down {down_s}, Up {up_s}) | {status}");
                } else {
                    println!("  Blocked | {status}");
                }
            }
            Some(r) => {
                let down_s = r
                    .download_limit_bps
                    .map(format_rate_dual)
                    .unwrap_or_else(|| "Unlimited".to_string());
                let up_s = r
                    .upload_limit_bps
                    .map(format_rate_dual)
                    .unwrap_or_else(|| "Unlimited".to_string());
                println!("  Down: {down_s} | Up: {up_s} | {status}");
            }
        }
    }

    if !snapshot.shaper_enabled {
        eprintln!("⚠ Global shaper is disabled. Rule saved; run 'nnshaper enable' to activate.");
    }
    if !snapshot.shaper_available {
        eprintln!(
            "⚠ Kernel shaper is unavailable (daemon running without root/pf). Rule saved only."
        );
    }
    if kind == MutationKind::Limit && rule.map(|r| r.blocked).unwrap_or(false) {
        eprintln!(
            "ℹ App is currently blocked; new speed limits are saved and will apply after 'nnshaper unblock'."
        );
    }
}

pub fn print_status(
    snapshot: &DaemonSnapshot,
    daemon_version: Option<&str>,
    unit: DisplayUnit,
    json: bool,
) {
    let limited_count = snapshot
        .apps
        .iter()
        .filter(|a| {
            a.rule
                .as_ref()
                .map(|r| r.download_limit_bps.is_some() || r.upload_limit_bps.is_some())
                .unwrap_or(false)
        })
        .count();
    let blocked_count = snapshot
        .apps
        .iter()
        .filter(|a| a.rule.as_ref().map(|r| r.blocked).unwrap_or(false))
        .count();

    if json {
        let payload = StatusJson {
            ok: true,
            daemon_version,
            primary_interface: &snapshot.primary_interface,
            shaper_enabled: snapshot.shaper_enabled,
            shaper_available: snapshot.shaper_available,
            global_rx_bps: snapshot.global_rx_bps,
            global_tx_bps: snapshot.global_tx_bps,
            session_rx_bytes: snapshot.session_rx_bytes,
            session_tx_bytes: snapshot.session_tx_bytes,
            apps_count: snapshot.apps.len(),
            limited_count,
            blocked_count,
            global_rule: snapshot.global_rule.as_ref(),
        };
        if let Ok(s) = serde_json::to_string(&payload) {
            println!("{s}");
        }
        return;
    }

    let ver = daemon_version.unwrap_or("unknown");
    let mode = if !snapshot.shaper_available {
        "Unavailable (no root/pf)"
    } else if snapshot.shaper_enabled {
        "Enabled"
    } else {
        "Disabled"
    };

    println!("nnshaperd: running (v{ver})");
    println!("Shaper:    {mode}");
    println!("Interface: {}", snapshot.primary_interface);
    println!(
        "Speed:     ↓ {}  ↑ {}",
        format_rate(snapshot.global_rx_bps, unit),
        format_rate(snapshot.global_tx_bps, unit)
    );
    println!(
        "Session:   ↓ {}  ↑ {}",
        format_bytes(snapshot.session_rx_bytes),
        format_bytes(snapshot.session_tx_bytes)
    );
    println!(
        "Rules:     {} limited, {} blocked ({} tracked apps)",
        limited_count,
        blocked_count,
        snapshot.apps.len()
    );
    if let Some(g) = snapshot.global_rule.as_ref().filter(|g| g.has_limit()) {
        let down = g
            .download_limit_bps
            .map(|v| format_rate(v, unit))
            .unwrap_or_else(|| "Unlimited".to_string());
        let up = g
            .upload_limit_bps
            .map(|v| format_rate(v, unit))
            .unwrap_or_else(|| "Unlimited".to_string());
        println!("Global:    ↓ {down} | ↑ {up}");
    }
}

pub fn print_global_rule_echo(snapshot: &DaemonSnapshot, json: bool, quiet: bool) {
    let rule = snapshot.global_rule.as_ref().filter(|g| g.has_limit());
    if json {
        if !quiet {
            let payload = GlobalRuleEchoJson {
                ok: true,
                global_rule: rule,
                shaper_enabled: snapshot.shaper_enabled,
                shaper_available: snapshot.shaper_available,
            };
            if let Ok(s) = serde_json::to_string(&payload) {
                println!("{s}");
            }
        }
        return;
    }

    if !quiet {
        match rule {
            None => println!("✓ Global limit cleared"),
            Some(g) => {
                let down = g
                    .download_limit_bps
                    .map(format_rate_dual)
                    .unwrap_or_else(|| "Unlimited".to_string());
                let up = g
                    .upload_limit_bps
                    .map(format_rate_dual)
                    .unwrap_or_else(|| "Unlimited".to_string());
                println!("✓ Global limit updated");
                println!("  Down: {down} | Up: {up}");
            }
        }
    }

    if !snapshot.shaper_enabled {
        eprintln!("⚠ Global shaper is disabled. Rule saved; run 'nnshaper enable' to activate.");
    }
    if !snapshot.shaper_available {
        eprintln!(
            "⚠ Kernel shaper is unavailable (daemon running without root/pf). Rule saved only."
        );
    }
}

pub fn print_apps_table(apps: &[&AppTrafficEntry], unit: DisplayUnit, json: bool) {
    if json {
        let payload = AppsListJson {
            ok: true,
            apps: apps.to_vec(),
        };
        if let Ok(s) = serde_json::to_string(&payload) {
            println!("{s}");
        }
        return;
    }

    if apps.is_empty() {
        println!("No matching apps.");
        return;
    }

    let name_w = apps
        .iter()
        .map(|a| a.name.chars().count())
        .max()
        .unwrap_or(4)
        .clamp(4, 28);

    println!(
        "{:<name_w$}  {:>11}  {:>11}  {:>5}  {}",
        "APP", "DOWN", "UP", "PIDS", "RULE"
    );

    for app in apps {
        let name = truncate_str(&app.name, name_w);
        let down = format_rate(app.rx_bps, unit);
        let up = format_rate(app.tx_bps, unit);
        let pids = app.pids.len();
        let rule_str = format_rule_summary(app.rule.as_ref(), unit);
        println!("{name:<name_w$}  {down:>11}  {up:>11}  {pids:>5}  {rule_str}");
    }
}

pub fn print_rules_table(apps: &[&AppTrafficEntry], unit: DisplayUnit, json: bool) {
    if json {
        let payload = AppsListJson {
            ok: true,
            apps: apps.to_vec(),
        };
        if let Ok(s) = serde_json::to_string(&payload) {
            println!("{s}");
        }
        return;
    }

    if apps.is_empty() {
        println!("No active rules.");
        return;
    }

    let name_w = apps
        .iter()
        .map(|a| a.name.chars().count())
        .max()
        .unwrap_or(4)
        .clamp(4, 28);

    println!(
        "{:<name_w$}  {:<9}  {:>12}  {:>12}  {}",
        "APP", "STATE", "DOWN LIMIT", "UP LIMIT", "ID"
    );

    for app in apps {
        let Some(rule) = app.rule.as_ref() else {
            continue;
        };
        let name = truncate_str(&app.name, name_w);
        let state = if rule.blocked {
            "Blocked"
        } else if !app.pids.is_empty() {
            "Active"
        } else {
            "Preset"
        };
        let down = rule
            .download_limit_bps
            .map(|v| format_rate(v, unit))
            .unwrap_or_else(|| "-".to_string());
        let up = rule
            .upload_limit_bps
            .map(|v| format_rate(v, unit))
            .unwrap_or_else(|| "-".to_string());
        println!("{name:<name_w$}  {state:<9}  {down:>12}  {up:>12}  {}", app.app_id);
    }
}

pub fn print_simple_action(action: &str, enabled: Option<bool>, message: &str, json: bool, quiet: bool) {
    if quiet {
        return;
    }
    if json {
        let payload = SimpleOkJson {
            ok: true,
            action: Some(action),
            enabled,
        };
        if let Ok(s) = serde_json::to_string(&payload) {
            println!("{s}");
        }
    } else {
        println!("✓ {message}");
    }
}

fn format_rule_summary(rule: Option<&AppRule>, unit: DisplayUnit) -> String {
    let Some(r) = rule else {
        return "-".to_string();
    };
    let mut parts = Vec::new();
    if r.blocked {
        parts.push("Blocked".to_string());
    }
    if let Some(d) = r.download_limit_bps {
        parts.push(format!("↓{}", format_rate(d, unit)));
    }
    if let Some(u) = r.upload_limit_bps {
        parts.push(format!("↑{}", format_rate(u, unit)));
    }
    if parts.is_empty() {
        "-".to_string()
    } else {
        parts.join(" ")
    }
}

fn truncate_str(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    if max_chars <= 1 {
        return "…".to_string();
    }
    let mut out: String = s.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}
