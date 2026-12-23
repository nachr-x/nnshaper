#[cfg(unix)]
mod client;
#[cfg(unix)]
mod format;
#[cfg(unix)]
mod rate;
#[cfg(unix)]
mod resolve;

#[cfg(not(unix))]
fn main() {
    eprintln!("nnshaper CLI is currently supported on macOS/Unix only.");
    std::process::exit(1);
}

#[cfg(unix)]
mod unix_cli {
use super::{client, format, rate, resolve};
use std::env;
use std::process;

use nnshaperd::protocol::AppTrafficEntry;

use client::{IpcClient, DEFAULT_SOCKET_PATH};
use format::{
    print_apps_table, print_global_rule_echo, print_rule_echo, print_rules_table,
    print_simple_action, print_status, MutationKind,
};
use rate::{parse_rate_spec, DisplayUnit, RateSpec};
use resolve::resolve_target;

const VERSION: &str = env!("CARGO_PKG_VERSION");

enum CliError {
    Usage(String),
    Runtime(String),
}

struct GlobalOpts {
    json: bool,
    quiet: bool,
    unit: DisplayUnit,
    socket: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ListFilter {
    All,
    Active,
    Limited,
    Blocked,
}

pub fn main() {
    match run() {
        Ok(()) => {}
        Err(CliError::Usage(msg)) => {
            eprintln!("Error: {msg}\nRun 'nnshaper --help' for usage.");
            process::exit(2);
        }
        Err(CliError::Runtime(msg)) => {
            eprintln!("Error: {msg}");
            process::exit(1);
        }
    }
}

fn run() -> Result<(), CliError> {
    let raw_args: Vec<String> = env::args().skip(1).collect();
    let default_socket = env::var("NNSHAPER_SOCKET")
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| DEFAULT_SOCKET_PATH.to_string());

    let mut opts = GlobalOpts {
        json: false,
        quiet: false,
        unit: DisplayUnit::Bytes,
        socket: default_socket,
    };

    let mut rest: Vec<String> = Vec::new();
    let mut i = 0;
    let mut after_double_dash = false;
    while i < raw_args.len() {
        let arg = &raw_args[i];
        if after_double_dash {
            rest.push(arg.clone());
            i += 1;
            continue;
        }
        match arg.as_str() {
            "--" => {
                after_double_dash = true;
            }
            "-h" | "--help" => {
                print_help();
                return Ok(());
            }
            "-V" | "--version" => {
                println!("nnshaper {VERSION}");
                return Ok(());
            }
            "--json" => {
                opts.json = true;
            }
            "-q" | "--quiet" => {
                opts.quiet = true;
            }
            "--unit" => {
                let val = raw_args
                    .get(i + 1)
                    .ok_or_else(|| CliError::Usage("Missing value for '--unit'.".to_string()))?;
                opts.unit = parse_unit(val)?;
                i += 1;
            }
            "--socket" => {
                let val = raw_args
                    .get(i + 1)
                    .ok_or_else(|| CliError::Usage("Missing value for '--socket'.".to_string()))?;
                opts.socket = val.clone();
                i += 1;
            }
            s if s.starts_with("--unit=") => {
                opts.unit = parse_unit(&s["--unit=".len()..])?;
            }
            s if s.starts_with("--socket=") => {
                opts.socket = s["--socket=".len()..].to_string();
            }
            _ => {
                rest.push(arg.clone());
            }
        }
        i += 1;
    }

    if rest.is_empty() {
        print_help();
        return Ok(());
    }

    let cmd = rest[0].as_str();
    let cmd_args = &rest[1..];

    match cmd {
        "status" => {
            if !cmd_args.is_empty() {
                return Err(CliError::Usage(format!(
                    "Unexpected argument '{}' for 'status'.",
                    cmd_args[0]
                )));
            }
            let mut client = IpcClient::connect(&opts.socket).map_err(CliError::Runtime)?;
            let ping = client.ping().map_err(CliError::Runtime)?;
            warn_if_version_mismatch(ping.version.as_deref(), opts.json);
            let snapshot = client.get_snapshot().map_err(CliError::Runtime)?;
            print_status(&snapshot, ping.version.as_deref(), opts.unit, opts.json);
        }
        "list" | "ls" => {
            let filter = parse_list_filter(cmd_args)?;
            let mut client = IpcClient::connect(&opts.socket).map_err(CliError::Runtime)?;
            maybe_warn_version(&mut client, opts.json);
            let snapshot = client.get_snapshot().map_err(CliError::Runtime)?;
            let apps = filter_apps(&snapshot.apps, filter);
            print_apps_table(&apps, opts.unit, opts.json);
        }
        "rules" => {
            if !cmd_args.is_empty() {
                return Err(CliError::Usage(format!(
                    "Unexpected argument '{}' for 'rules'.",
                    cmd_args[0]
                )));
            }
            let mut client = IpcClient::connect(&opts.socket).map_err(CliError::Runtime)?;
            maybe_warn_version(&mut client, opts.json);
            let snapshot = client.get_snapshot().map_err(CliError::Runtime)?;
            let apps: Vec<&AppTrafficEntry> =
                snapshot.apps.iter().filter(|a| a.rule.is_some()).collect();
            print_rules_table(&apps, opts.unit, opts.json);
        }
        "limit" => cmd_limit(cmd_args, &opts)?,
        "global-limit" => cmd_global_limit(cmd_args, &opts)?,
        "global-clear" => cmd_global_clear(cmd_args, &opts)?,
        "unlimit" => cmd_simple_target(cmd_args, &opts, MutationKind::Unlimit)?,
        "block" => cmd_simple_target(cmd_args, &opts, MutationKind::Block)?,
        "unblock" => cmd_simple_target(cmd_args, &opts, MutationKind::Unblock)?,
        "clear" => cmd_simple_target(cmd_args, &opts, MutationKind::Clear)?,
        "enable" | "on" => {
            if !cmd_args.is_empty() {
                return Err(CliError::Usage(format!(
                    "Unexpected argument '{}' for '{cmd}'.",
                    cmd_args[0]
                )));
            }
            let mut client = IpcClient::connect(&opts.socket).map_err(CliError::Runtime)?;
            client.set_enabled(true).map_err(CliError::Runtime)?;
            print_simple_action(
                "enable",
                Some(true),
                "Global shaper enabled.",
                opts.json,
                opts.quiet,
            );
        }
        "disable" | "off" => {
            if !cmd_args.is_empty() {
                return Err(CliError::Usage(format!(
                    "Unexpected argument '{}' for '{cmd}'.",
                    cmd_args[0]
                )));
            }
            let mut client = IpcClient::connect(&opts.socket).map_err(CliError::Runtime)?;
            client.set_enabled(false).map_err(CliError::Runtime)?;
            print_simple_action(
                "disable",
                Some(false),
                "Global shaper disabled (rules are preserved).",
                opts.json,
                opts.quiet,
            );
        }
        "reset" => {
            if !cmd_args.is_empty() {
                return Err(CliError::Usage(format!(
                    "Unexpected argument '{}' for 'reset'.",
                    cmd_args[0]
                )));
            }
            let mut client = IpcClient::connect(&opts.socket).map_err(CliError::Runtime)?;
            client.reset_all().map_err(CliError::Runtime)?;
            print_simple_action(
                "reset",
                None,
                "All rules cleared.",
                opts.json,
                opts.quiet,
            );
        }
        other => {
            return Err(CliError::Usage(format!("Unknown command '{other}'.")));
        }
    }

    Ok(())
}

fn cmd_limit(args: &[String], opts: &GlobalOpts) -> Result<(), CliError> {
    let mut target: Option<String> = None;
    let mut down_spec: Option<RateSpec> = None;
    let mut up_spec: Option<RateSpec> = None;
    let mut force_bin = false;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--down" | "-d" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| CliError::Usage("Missing value for '--down'.".to_string()))?;
                down_spec = Some(parse_rate_spec(val).map_err(CliError::Usage)?);
                i += 1;
            }
            "--up" | "-u" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| CliError::Usage("Missing value for '--up'.".to_string()))?;
                up_spec = Some(parse_rate_spec(val).map_err(CliError::Usage)?);
                i += 1;
            }
            s if s.starts_with("--down=") => {
                let val = &s["--down=".len()..];
                down_spec = Some(parse_rate_spec(val).map_err(CliError::Usage)?);
            }
            s if s.starts_with("--up=") => {
                let val = &s["--up=".len()..];
                up_spec = Some(parse_rate_spec(val).map_err(CliError::Usage)?);
            }
            "--bin" => {
                force_bin = true;
            }
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!(
                    "Unknown flag '{s}' for 'limit'."
                )));
            }
            _ => {
                if target.is_some() {
                    return Err(CliError::Usage(format!(
                        "Unexpected extra argument '{}' for 'limit'.",
                        args[i]
                    )));
                }
                target = Some(args[i].clone());
            }
        }
        i += 1;
    }

    let target_str = target
        .ok_or_else(|| CliError::Usage("Missing <target> for 'limit'.".to_string()))?;
    if down_spec.is_none() && up_spec.is_none() {
        return Err(CliError::Usage(
            "Specify at least one of '--down <rate>' or '--up <rate>'.".to_string(),
        ));
    }

    let mut client = IpcClient::connect(&opts.socket).map_err(CliError::Runtime)?;
    maybe_warn_version(&mut client, opts.json);
    let snapshot = client.get_snapshot().map_err(CliError::Runtime)?;
    let resolved =
        resolve_target(&target_str, force_bin, &snapshot).map_err(CliError::Runtime)?;

    let existing = snapshot
        .apps
        .iter()
        .find(|a| a.app_id == resolved.app_id)
        .and_then(|a| a.rule.as_ref());

    let new_down = match down_spec {
        Some(RateSpec::Clear) => None,
        Some(RateSpec::Limit(bps)) => Some(bps),
        None => existing.and_then(|r| r.download_limit_bps),
    };
    let new_up = match up_spec {
        Some(RateSpec::Clear) => None,
        Some(RateSpec::Limit(bps)) => Some(bps),
        None => existing.and_then(|r| r.upload_limit_bps),
    };
    let blocked = existing.map(|r| r.blocked).unwrap_or(false);

    client
        .set_rule(resolved.app_id.clone(), new_down, new_up, blocked)
        .map_err(CliError::Runtime)?;
    let after = client.get_snapshot().map_err(CliError::Runtime)?;
    print_rule_echo(MutationKind::Limit, &resolved, &after, opts.json, opts.quiet);
    Ok(())
}

fn cmd_global_limit(args: &[String], opts: &GlobalOpts) -> Result<(), CliError> {
    let mut down_spec: Option<RateSpec> = None;
    let mut up_spec: Option<RateSpec> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--down" | "-d" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| CliError::Usage("Missing value for '--down'.".to_string()))?;
                down_spec = Some(parse_rate_spec(val).map_err(CliError::Usage)?);
                i += 1;
            }
            "--up" | "-u" => {
                let val = args
                    .get(i + 1)
                    .ok_or_else(|| CliError::Usage("Missing value for '--up'.".to_string()))?;
                up_spec = Some(parse_rate_spec(val).map_err(CliError::Usage)?);
                i += 1;
            }
            s if s.starts_with("--down=") => {
                let val = &s["--down=".len()..];
                down_spec = Some(parse_rate_spec(val).map_err(CliError::Usage)?);
            }
            s if s.starts_with("--up=") => {
                let val = &s["--up=".len()..];
                up_spec = Some(parse_rate_spec(val).map_err(CliError::Usage)?);
            }
            other => {
                return Err(CliError::Usage(format!(
                    "Unexpected argument '{other}' for 'global-limit'."
                )));
            }
        }
        i += 1;
    }

    if down_spec.is_none() && up_spec.is_none() {
        return Err(CliError::Usage(
            "Specify at least one of '--down <rate>' or '--up <rate>'.".to_string(),
        ));
    }

    let mut client = IpcClient::connect(&opts.socket).map_err(CliError::Runtime)?;
    maybe_warn_version(&mut client, opts.json);
    let snapshot = client.get_snapshot().map_err(CliError::Runtime)?;
    let existing = snapshot.global_rule.as_ref();

    let new_down = match down_spec {
        Some(RateSpec::Clear) => None,
        Some(RateSpec::Limit(bps)) => Some(bps),
        None => existing.and_then(|r| r.download_limit_bps),
    };
    let new_up = match up_spec {
        Some(RateSpec::Clear) => None,
        Some(RateSpec::Limit(bps)) => Some(bps),
        None => existing.and_then(|r| r.upload_limit_bps),
    };

    client
        .set_global_rule(new_down, new_up)
        .map_err(CliError::Runtime)?;
    let after = client.get_snapshot().map_err(CliError::Runtime)?;
    print_global_rule_echo(&after, opts.json, opts.quiet);
    Ok(())
}

fn cmd_global_clear(args: &[String], opts: &GlobalOpts) -> Result<(), CliError> {
    if !args.is_empty() {
        return Err(CliError::Usage(format!(
            "Unexpected argument '{}' for 'global-clear'.",
            args[0]
        )));
    }
    let mut client = IpcClient::connect(&opts.socket).map_err(CliError::Runtime)?;
    maybe_warn_version(&mut client, opts.json);
    client
        .set_global_rule(None, None)
        .map_err(CliError::Runtime)?;
    let after = client.get_snapshot().map_err(CliError::Runtime)?;
    print_global_rule_echo(&after, opts.json, opts.quiet);
    Ok(())
}

fn cmd_simple_target(
    args: &[String],
    opts: &GlobalOpts,
    kind: MutationKind,
) -> Result<(), CliError> {
    let mut target: Option<String> = None;
    let mut force_bin = false;

    for arg in args {
        match arg.as_str() {
            "--bin" => force_bin = true,
            s if s.starts_with('-') => {
                return Err(CliError::Usage(format!("Unknown flag '{s}'.")));
            }
            _ => {
                if target.is_some() {
                    return Err(CliError::Usage(format!(
                        "Unexpected extra argument '{arg}'."
                    )));
                }
                target = Some(arg.clone());
            }
        }
    }

    let cmd_name = match kind {
        MutationKind::Unlimit => "unlimit",
        MutationKind::Block => "block",
        MutationKind::Unblock => "unblock",
        MutationKind::Clear => "clear",
        MutationKind::Limit => "limit",
    };
    let target_str = target
        .ok_or_else(|| CliError::Usage(format!("Missing <target> for '{cmd_name}'.")))?;

    let mut client = IpcClient::connect(&opts.socket).map_err(CliError::Runtime)?;
    maybe_warn_version(&mut client, opts.json);
    let snapshot = client.get_snapshot().map_err(CliError::Runtime)?;
    let resolved =
        resolve_target(&target_str, force_bin, &snapshot).map_err(CliError::Runtime)?;

    let existing = snapshot
        .apps
        .iter()
        .find(|a| a.app_id == resolved.app_id)
        .and_then(|a| a.rule.as_ref());

    let (new_down, new_up, new_blocked) = match kind {
        MutationKind::Unlimit => (None, None, existing.map(|r| r.blocked).unwrap_or(false)),
        MutationKind::Block => (
            existing.and_then(|r| r.download_limit_bps),
            existing.and_then(|r| r.upload_limit_bps),
            true,
        ),
        MutationKind::Unblock => (
            existing.and_then(|r| r.download_limit_bps),
            existing.and_then(|r| r.upload_limit_bps),
            false,
        ),
        MutationKind::Clear => (None, None, false),
        MutationKind::Limit => unreachable!(),
    };

    client
        .set_rule(resolved.app_id.clone(), new_down, new_up, new_blocked)
        .map_err(CliError::Runtime)?;
    let after = client.get_snapshot().map_err(CliError::Runtime)?;
    print_rule_echo(kind, &resolved, &after, opts.json, opts.quiet);
    Ok(())
}

fn parse_unit(val: &str) -> Result<DisplayUnit, CliError> {
    match val.to_ascii_lowercase().as_str() {
        "bytes" | "byte" | "mb/s" | "b/s" => Ok(DisplayUnit::Bytes),
        "bits" | "bit" | "mbps" | "bps" => Ok(DisplayUnit::Bits),
        _ => Err(CliError::Usage(format!(
            "Invalid unit '{val}'. Use 'bytes' or 'bits'."
        ))),
    }
}

fn parse_list_filter(args: &[String]) -> Result<ListFilter, CliError> {
    let mut filter = ListFilter::All;
    for arg in args {
        match arg.as_str() {
            "--active" => filter = ListFilter::Active,
            "--limited" => filter = ListFilter::Limited,
            "--blocked" => filter = ListFilter::Blocked,
            "--all" => filter = ListFilter::All,
            other => {
                return Err(CliError::Usage(format!(
                    "Unknown flag '{other}' for 'list'."
                )));
            }
        }
    }
    Ok(filter)
}

fn filter_apps(apps: &[AppTrafficEntry], filter: ListFilter) -> Vec<&AppTrafficEntry> {
    apps.iter()
        .filter(|a| match filter {
            ListFilter::All => true,
            ListFilter::Active => a.rx_bps > 0 || a.tx_bps > 0,
            ListFilter::Limited => a
                .rule
                .as_ref()
                .map(|r| r.download_limit_bps.is_some() || r.upload_limit_bps.is_some())
                .unwrap_or(false),
            ListFilter::Blocked => a.rule.as_ref().map(|r| r.blocked).unwrap_or(false),
        })
        .collect()
}

fn maybe_warn_version(client: &mut IpcClient, json: bool) {
    if json {
        return;
    }
    if let Ok(ping) = client.ping() {
        warn_if_version_mismatch(ping.version.as_deref(), json);
    }
}

fn warn_if_version_mismatch(daemon_ver: Option<&str>, json: bool) {
    if json {
        return;
    }
    if let Some(ver) = daemon_ver {
        if ver != VERSION {
            eprintln!(
                "⚠ Version mismatch: nnshaper is v{VERSION}, nnshaperd is v{ver}. Reinstall daemon to sync."
            );
        }
    }
}

fn print_help() {
    print!(
        "nnshaper {VERSION} — CLI for nnShaper (macOS native network shaper)

USAGE:
    nnshaper <COMMAND> [OPTIONS]

COMMANDS:
    status                                 Show daemon status, speed, and rule counts
    list [--active|--limited|--blocked|--all]   List apps and traffic (alias: ls)
    rules                                  List active throttle and block rules
    limit <target> [--down <rate>] [--up <rate>] [--bin]
                                           Set download/upload limits (preserves other direction)
    global-limit [--down <rate>] [--up <rate>]
                                           Set system-wide bandwidth limit
    global-clear                           Clear system-wide bandwidth limit
    unlimit <target> [--bin]               Clear speed limits (preserves blocked state)
    block <target> [--bin]                 Block network access (preserves speed limits)
    unblock <target> [--bin]               Unblock network access (preserves speed limits)
    clear <target> [--bin]                 Remove all rules for an app
    enable | on                            Enable global shaper
    disable | off                          Disable global shaper (rules preserved)
    reset                                  Clear all rules

OPTIONS:
    --json                                 Output structured JSON
    -q, --quiet                            Suppress stdout confirmation output
    --unit <bytes|bits>                    Display unit (default: bytes)
    --socket <path>                        Daemon Unix socket (default: {DEFAULT_SOCKET_PATH})
    -V, --version                          Print version
    -h, --help                             Print help

RATE EXAMPLES:
    2MB, 500KB, 1.5MB/s, 10Mbps, 800Kb, 0 (or none/off/unlimited to clear)

TARGET EXAMPLES:
    \"Google Chrome\", chrome, curl, /Applications/Safari.app
"
    );
}
}

#[cfg(unix)]
fn main() {
    unix_cli::main();
}
