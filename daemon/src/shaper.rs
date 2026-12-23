use std::collections::{BTreeSet, HashMap};
use std::io::Write;
use std::process::{Command, Stdio};

use crate::config::{PersistedState, STATE_SCHEMA_VERSION};
use crate::ffi;
use crate::protocol::{AppRule, GlobalRule};

const PF_ANCHOR: &str = "com.apple/nnshaper";
const PIPE_GLOBAL_DL: u32 = 198;
const PIPE_GLOBAL_UL: u32 = 199;
const PIPE_BASE: u32 = 200;

/// XNU dummynet `dn_pipe.bandwidth` is signed 32-bit bit/s (INT32_MAX = 2,147,483,647).
/// Cap at 2,100,000 Kbit/s (2.10 Gbps = 262,500,000 B/s) so both 2.00 Gbps (2,000,000 Kbit/s)
/// and 250 MiB/s (2,097,152 Kbit/s) fit cleanly without ever overflowing 32-bit `dnctl`.
const MIN_PIPE_KBIT: u64 = 8;
const MAX_PIPE_KBIT: u64 = 2_100_000;
const MAX_LIMIT_BPS: u64 = 262_500_000;

#[derive(Debug, Clone, Default)]
pub struct AppSyncInput {
    pub tcp_ports: BTreeSet<u16>,
    pub udp_ports: BTreeSet<u16>,
    pub pids: Vec<i32>,
    pub storm_blackhole: bool,
}

#[derive(Debug, Clone)]
pub struct ResolvedAppPorts {
    pub app_id: String,
    pub tcp_ports: BTreeSet<u16>,
    pub udp_ports: BTreeSet<u16>,
    pub storm_blackhole: bool,
}

#[derive(Debug)]
pub struct ShaperEngine {
    pub enabled: bool,
    pub available: bool,
    pub rules: HashMap<String, AppRule>,
    pub global_rule: Option<GlobalRule>,
    /// app_id -> base pipe id (download = base, upload = base + 1)
    pipe_allocs: HashMap<String, u32>,
    next_pipe_slot: u32,
    /// pipe_id -> configured kbit/s
    active_pipe_kbits: HashMap<u32, u64>,
    pf_token: Option<String>,
    last_ruleset: String,
    pub active_ports_by_app: HashMap<String, usize>,
}

pub fn is_self_app_id(app_id: &str) -> bool {
    let lower = app_id.trim().to_ascii_lowercase();
    lower == "bin:nnshaperd" || lower == "bin:nnshaper" || lower.ends_with("/nnshaper.app")
}

impl ShaperEngine {
    pub fn new(no_pf: bool) -> Self {
        let available = !no_pf && ffi::is_root();
        if available {
            let _ = Command::new("/sbin/pfctl")
                .args(["-a", PF_ANCHOR, "-F", "all"])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status();
        }
        Self {
            enabled: true,
            available,
            rules: HashMap::new(),
            global_rule: None,
            pipe_allocs: HashMap::new(),
            next_pipe_slot: 0,
            active_pipe_kbits: HashMap::new(),
            pf_token: None,
            last_ruleset: String::new(),
            active_ports_by_app: HashMap::new(),
        }
    }

    pub fn set_rule(&mut self, mut rule: AppRule) {
        if rule.app_id.trim().is_empty() {
            return;
        }
        if rule.blocked && is_self_app_id(&rule.app_id) {
            rule.blocked = false;
        }
        rule.download_limit_bps = rule.download_limit_bps.map(|v| v.min(MAX_LIMIT_BPS));
        rule.upload_limit_bps = rule.upload_limit_bps.map(|v| v.min(MAX_LIMIT_BPS));
        if !rule.blocked && rule.download_limit_bps.is_none() && rule.upload_limit_bps.is_none() {
            self.rules.remove(&rule.app_id);
        } else {
            self.rules.insert(rule.app_id.clone(), rule);
        }
    }

    pub fn has_global_rule(&self) -> bool {
        self.global_rule
            .as_ref()
            .map(|g| g.has_limit())
            .unwrap_or(false)
    }

    pub fn set_global_rule(
        &mut self,
        download_limit_bps: Option<u64>,
        upload_limit_bps: Option<u64>,
    ) {
        let dl = download_limit_bps.map(|v| v.min(MAX_LIMIT_BPS));
        let ul = upload_limit_bps.map(|v| v.min(MAX_LIMIT_BPS));
        if dl.is_none() && ul.is_none() {
            self.global_rule = None;
        } else {
            self.global_rule = Some(GlobalRule {
                download_limit_bps: dl,
                upload_limit_bps: ul,
            });
        }
    }

    pub fn export_state(&self) -> PersistedState {
        let mut rules: Vec<AppRule> = self.rules.values().cloned().collect();
        rules.sort_by(|a, b| a.app_id.cmp(&b.app_id));
        PersistedState {
            version: STATE_SCHEMA_VERSION,
            enabled: self.enabled,
            rules,
            global_rule: self.global_rule.clone(),
        }
    }

    pub fn apply_persisted_state(&mut self, state: PersistedState) {
        self.enabled = state.enabled;
        self.rules.clear();
        for rule in state.rules {
            self.set_rule(rule);
        }
        if let Some(g) = state.global_rule {
            self.set_global_rule(g.download_limit_bps, g.upload_limit_bps);
        } else {
            self.global_rule = None;
        }
    }

    pub fn reset_all(&mut self) {
        self.rules.clear();
        self.global_rule = None;
    }

    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }

    fn alloc_pipe_base(&mut self, app_id: &str) -> u32 {
        if let Some(&base) = self.pipe_allocs.get(app_id) {
            return base;
        }
        let base = PIPE_BASE + self.next_pipe_slot * 2;
        self.next_pipe_slot += 1;
        self.pipe_allocs.insert(app_id.to_string(), base);
        base
    }

    /// Synchronizes live sockets combining real-time `ntstat` ports with `proc_pidfdinfo` fallback,
    /// updating dnctl pipes + pf anchor only when the rendered ruleset or pipe bandwidth changes.
    pub fn sync_with_inputs(
        &mut self,
        inputs: &HashMap<String, AppSyncInput>,
        primary_interface: &str,
    ) {
        let mut ports_cache: Vec<ResolvedAppPorts> = Vec::new();
        self.active_ports_by_app.clear();

        // Sort app_ids deterministically so rendered pf rules are stable
        let mut app_ids: Vec<String> = self.rules.keys().cloned().collect();
        app_ids.sort();

        for app_id in &app_ids {
            let mut tcp_ports = BTreeSet::new();
            let mut udp_ports = BTreeSet::new();
            let mut storm_blackhole = false;

            if let Some(inp) = inputs.get(app_id) {
                tcp_ports.extend(inp.tcp_ports.iter().copied().filter(|&p| p > 0));
                udp_ports.extend(inp.udp_ports.iter().copied().filter(|&p| p > 0));
                storm_blackhole = inp.storm_blackhole;

                for &pid in &inp.pids {
                    if !crate::process::pid_belongs_to_app(pid, app_id) {
                        continue;
                    }
                    for entry in ffi::pid_inet_ports(pid) {
                        if entry.local_port == 0 {
                            continue;
                        }
                        if entry.proto == 6 {
                            tcp_ports.insert(entry.local_port);
                        } else if entry.proto == 17 {
                            udp_ports.insert(entry.local_port);
                        }
                    }
                }
            }

            let total = tcp_ports.len() + udp_ports.len();
            self.active_ports_by_app.insert(app_id.clone(), total);
            ports_cache.push(ResolvedAppPorts {
                app_id: app_id.clone(),
                tcp_ports,
                udp_ports,
                storm_blackhole,
            });
        }

        if !self.available {
            return;
        }

        let has_global = self.has_global_rule();
        if !self.enabled || (self.rules.is_empty() && !has_global) {
            self.clear_pf_anchor(false);
            self.prune_unused_pipes(&HashMap::new());
            self.release_pf_token();
            return;
        }

        let global_dl = self.global_rule.as_ref().and_then(|g| g.download_limit_bps);
        let global_ul = self.global_rule.as_ref().and_then(|g| g.upload_limit_bps);

        // Ensure pipes are allocated & configured for throttled apps and global limits
        let mut desired_pipes: HashMap<u32, u64> = HashMap::new();
        let mut pipe_map: HashMap<String, (Option<u32>, Option<u32>)> = HashMap::new();

        let global_dl_pipe = global_dl.map(|bps| {
            let kbit = bps_to_kbit(bps);
            desired_pipes.insert(PIPE_GLOBAL_DL, kbit);
            PIPE_GLOBAL_DL
        });
        let global_ul_pipe = global_ul.map(|bps| {
            let kbit = bps_to_kbit(bps);
            desired_pipes.insert(PIPE_GLOBAL_UL, kbit);
            PIPE_GLOBAL_UL
        });

        for app_id in &app_ids {
            let Some((blocked, dl_bps, ul_bps)) = self
                .rules
                .get(app_id)
                .map(|r| (r.blocked, r.download_limit_bps, r.upload_limit_bps))
            else {
                continue;
            };
            if blocked {
                continue;
            }
            let base = self.alloc_pipe_base(app_id);
            let dl_pipe = dl_bps.map(|bps| {
                let eff_bps = effective_app_pipe_bps(bps, global_dl);
                let kbit = bps_to_kbit(eff_bps);
                desired_pipes.insert(base, kbit);
                base
            });
            let ul_pipe = ul_bps.map(|bps| {
                let eff_bps = effective_app_pipe_bps(bps, global_ul);
                let kbit = bps_to_kbit(eff_bps);
                desired_pipes.insert(base + 1, kbit);
                base + 1
            });
            pipe_map.insert(app_id.clone(), (dl_pipe, ul_pipe));
        }

        // Apply dnctl pipe changes dynamically without reloading pf rules
        for (pipe_id, kbit) in &desired_pipes {
            if self.active_pipe_kbits.get(pipe_id) != Some(kbit) {
                if configure_dnctl_pipe(*pipe_id, *kbit) {
                    self.active_pipe_kbits.insert(*pipe_id, *kbit);
                }
            }
        }

        // Render and apply pf ruleset if changed before deleting any unused pipes
        let ruleset = render_pf_ruleset(
            &ports_cache,
            &self.rules,
            &pipe_map,
            (global_dl_pipe, global_ul_pipe),
            primary_interface,
        );
        if ruleset != self.last_ruleset {
            if ruleset.is_empty() {
                self.clear_pf_anchor(false);
            } else {
                self.ensure_pf_enabled();
                if load_pf_anchor(&ruleset) {
                    self.last_ruleset = ruleset;
                }
            }
        }

        self.prune_unused_pipes(&desired_pipes);
    }

    fn ensure_pf_enabled(&mut self) {
        if self.pf_token.is_some() {
            return;
        }
        match Command::new("/sbin/pfctl").arg("-E").output() {
            Ok(out) => {
                let combined = format!(
                    "{}\n{}",
                    String::from_utf8_lossy(&out.stdout),
                    String::from_utf8_lossy(&out.stderr)
                );
                for line in combined.lines() {
                    if line.contains("Token") {
                        if let Some(tok) = line.split_whitespace().last() {
                            if !tok.is_empty() {
                                self.pf_token = Some(tok.to_string());
                                break;
                            }
                        }
                    }
                }
                if !out.status.success() {
                    eprintln!(
                        "pfctl -E exited with {}: {}",
                        out.status,
                        combined.trim()
                    );
                }
            }
            Err(err) => {
                eprintln!("failed to run pfctl -E: {err}");
            }
        }
    }

    fn clear_pf_anchor(&mut self, force: bool) {
        if force || !self.last_ruleset.is_empty() || !self.active_pipe_kbits.is_empty() {
            match Command::new("/sbin/pfctl")
                .args(["-a", PF_ANCHOR, "-F", "all"])
                .output()
            {
                Ok(out) if out.status.success() => {
                    self.last_ruleset.clear();
                }
                Ok(out) => {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    eprintln!(
                        "pfctl -a {PF_ANCHOR} -F all failed ({}): {}",
                        out.status,
                        stderr.trim()
                    );
                }
                Err(err) => {
                    eprintln!("failed to run pfctl -a {PF_ANCHOR} -F all: {err}");
                }
            }
        }
    }

    fn prune_unused_pipes(&mut self, desired_pipes: &HashMap<u32, u64>) {
        let stale: Vec<u32> = self
            .active_pipe_kbits
            .keys()
            .copied()
            .filter(|id| !desired_pipes.contains_key(id))
            .collect();
        for pipe_id in stale {
            if delete_dnctl_pipe(pipe_id) {
                self.active_pipe_kbits.remove(&pipe_id);
            }
        }
    }

    fn release_pf_token(&mut self) {
        if let Some(token) = self.pf_token.take() {
            match Command::new("/sbin/pfctl").args(["-X", &token]).output() {
                Ok(out) if !out.status.success() => {
                    let stderr = String::from_utf8_lossy(&out.stderr);
                    eprintln!("pfctl -X {token} failed ({}): {}", out.status, stderr.trim());
                }
                Err(err) => {
                    eprintln!("failed to run pfctl -X {token}: {err}");
                }
                _ => {}
            }
        }
    }

    pub fn shutdown(&mut self) {
        if !self.available {
            return;
        }
        self.clear_pf_anchor(true);
        self.prune_unused_pipes(&HashMap::new());
        self.release_pf_token();
    }
}

impl Drop for ShaperEngine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

pub fn bps_to_kbit(bytes_per_sec: u64) -> u64 {
    let kbit = (bytes_per_sec.saturating_mul(8)) / 1000;
    kbit.clamp(MIN_PIPE_KBIT, MAX_PIPE_KBIT)
}

pub fn pipe_queue_arg(kbit: u64) -> &'static str {
    if kbit >= 600_000 {
        "960Kbytes"
    } else if kbit >= 200_000 {
        "512Kbytes"
    } else if kbit >= 50_000 {
        "256Kbytes"
    } else {
        "50"
    }
}

fn format_port_spec(ports: &BTreeSet<u16>) -> String {
    if ports.len() == 1 {
        let p = ports.iter().next().copied().unwrap_or(0);
        format!("port {p}")
    } else {
        let joined: Vec<String> = ports.iter().map(|p| p.to_string()).collect();
        format!("port {{ {} }}", joined.join(", "))
    }
}

pub fn pf_global_iface_clause(primary_interface: &str) -> String {
    let trimmed = primary_interface.trim();
    let valid = !trimmed.is_empty()
        && trimmed != "--"
        && trimmed != "lo0"
        && trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
    if valid {
        format!("on {trimmed}")
    } else {
        "on ! lo0".to_string()
    }
}

pub fn effective_app_pipe_bps(app_bps: u64, global_bps: Option<u64>) -> u64 {
    global_bps.map(|g| app_bps.min(g)).unwrap_or(app_bps)
}

pub fn render_pf_ruleset(
    ports_list: &[ResolvedAppPorts],
    rules: &HashMap<String, AppRule>,
    pipe_map: &HashMap<String, (Option<u32>, Option<u32>)>,
    global_pipes: (Option<u32>, Option<u32>),
    primary_interface: &str,
) -> String {
    let mut lines: Vec<String> = Vec::new();

    for entry in ports_list {
        let Some(rule) = rules.get(&entry.app_id) else {
            continue;
        };

        if rule.blocked {
            if entry.storm_blackhole {
                // Tight-loop retry storm protection: silently drop outbound SYN/UDP so kernel
                // TCP exponential backoff suspends rogue reconnect loops at 0% CPU.
                if !entry.tcp_ports.is_empty() {
                    let spec = format_port_spec(&entry.tcp_ports);
                    lines.push(format!("block drop quick proto tcp from any to any {spec}"));
                    lines.push(format!("block drop quick proto tcp from any {spec} to any"));
                }
                if !entry.udp_ports.is_empty() {
                    let spec = format_port_spec(&entry.udp_ports);
                    lines.push(format!("block drop quick proto udp from any to any {spec}"));
                    lines.push(format!("block drop quick proto udp from any {spec} to any"));
                }
            } else {
                // Fast-fail outbound (inject local RST / ICMP Port Unreachable so apps fail
                // immediately instead of hanging 75s, and cut local proxy tunnels on lo0) +
                // silent inbound drop (discard remote SYN+ACK / QUIC / DNS replies).
                if !entry.tcp_ports.is_empty() {
                    let spec = format_port_spec(&entry.tcp_ports);
                    lines.push(format!(
                        "block return-rst out quick proto tcp from any {spec} to any"
                    ));
                    lines.push(format!(
                        "block drop in quick proto tcp from any to any {spec}"
                    ));
                }
                if !entry.udp_ports.is_empty() {
                    let spec = format_port_spec(&entry.udp_ports);
                    lines.push(format!(
                        "block return out quick proto udp from any {spec} to any"
                    ));
                    lines.push(format!(
                        "block drop in quick proto udp from any to any {spec}"
                    ));
                }
            }
            continue;
        }

        if let Some(&(dl_pipe, ul_pipe)) = pipe_map.get(&entry.app_id) {
            if let Some(pipe_id) = dl_pipe {
                if !entry.tcp_ports.is_empty() {
                    let spec = format_port_spec(&entry.tcp_ports);
                    lines.push(format!(
                        "dummynet in quick proto tcp from any to any {spec} pipe {pipe_id}"
                    ));
                }
                if !entry.udp_ports.is_empty() {
                    let spec = format_port_spec(&entry.udp_ports);
                    lines.push(format!(
                        "dummynet in quick proto udp from any to any {spec} pipe {pipe_id}"
                    ));
                }
            }
            if let Some(pipe_id) = ul_pipe {
                if !entry.tcp_ports.is_empty() {
                    let spec = format_port_spec(&entry.tcp_ports);
                    lines.push(format!(
                        "dummynet out quick proto tcp from any {spec} to any pipe {pipe_id}"
                    ));
                }
                if !entry.udp_ports.is_empty() {
                    let spec = format_port_spec(&entry.udp_ports);
                    lines.push(format!(
                        "dummynet out quick proto udp from any {spec} to any pipe {pipe_id}"
                    ));
                }
            }
        }
    }

    let (global_dl_pipe, global_ul_pipe) = global_pipes;
    if global_dl_pipe.is_some() || global_ul_pipe.is_some() {
        let iface_clause = pf_global_iface_clause(primary_interface);
        if let Some(pipe_id) = global_dl_pipe {
            lines.push(format!(
                "dummynet in {iface_clause} proto tcp from any to any pipe {pipe_id}"
            ));
            lines.push(format!(
                "dummynet in {iface_clause} proto udp from any to any pipe {pipe_id}"
            ));
        }
        if let Some(pipe_id) = global_ul_pipe {
            lines.push(format!(
                "dummynet out {iface_clause} proto tcp from any to any pipe {pipe_id}"
            ));
            lines.push(format!(
                "dummynet out {iface_clause} proto udp from any to any pipe {pipe_id}"
            ));
        }
    }

    if lines.is_empty() {
        String::new()
    } else {
        format!("{}\n", lines.join("\n"))
    }
}

fn configure_dnctl_pipe(pipe_id: u32, kbit: u64) -> bool {
    let safe_kbit = kbit.clamp(MIN_PIPE_KBIT, MAX_PIPE_KBIT);
    let queue_arg = pipe_queue_arg(safe_kbit);
    match Command::new("/usr/sbin/dnctl")
        .args([
            "pipe",
            &pipe_id.to_string(),
            "config",
            "bw",
            &format!("{safe_kbit}Kbit/s"),
            "queue",
            queue_arg,
        ])
        .output()
    {
        Ok(out) if out.status.success() => true,
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            eprintln!(
                "dnctl pipe {pipe_id} config bw {safe_kbit}Kbit/s queue {queue_arg} failed ({}): {}",
                out.status,
                stderr.trim()
            );
            false
        }
        Err(err) => {
            eprintln!("failed to run dnctl pipe {pipe_id} config: {err}");
            false
        }
    }
}

fn delete_dnctl_pipe(pipe_id: u32) -> bool {
    match Command::new("/usr/sbin/dnctl")
        .args(["pipe", &pipe_id.to_string(), "delete"])
        .output()
    {
        Ok(out) if out.status.success() => true,
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            // Treat already-absent pipe as cleaned so we don't spin retrying delete.
            if stderr.contains("not found") || stderr.contains("No such") {
                return true;
            }
            eprintln!(
                "dnctl pipe {pipe_id} delete failed ({}): {}",
                out.status,
                stderr.trim()
            );
            false
        }
        Err(err) => {
            eprintln!("failed to run dnctl pipe {pipe_id} delete: {err}");
            false
        }
    }
}

fn load_pf_anchor(ruleset: &str) -> bool {
    let Ok(mut child) = Command::new("/sbin/pfctl")
        .args(["-a", PF_ANCHOR, "-f", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
    else {
        eprintln!("failed to spawn pfctl -a {PF_ANCHOR} -f -");
        return false;
    };

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(ruleset.as_bytes());
    }
    match child.wait_with_output() {
        Ok(out) if out.status.success() => true,
        Ok(out) => {
            let stderr = String::from_utf8_lossy(&out.stderr);
            eprintln!(
                "pfctl -a {PF_ANCHOR} -f - failed ({}): {}",
                out.status,
                stderr.trim()
            );
            false
        }
        Err(err) => {
            eprintln!("failed waiting on pfctl -a {PF_ANCHOR} -f -: {err}");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_throttle_and_block_rules_cleanly() {
        let mut tcp = BTreeSet::new();
        tcp.insert(59281);
        tcp.insert(59282);
        let mut udp = BTreeSet::new();
        udp.insert(5353);

        let ports = vec![
            ResolvedAppPorts {
                app_id: "/Applications/Google Chrome.app".into(),
                tcp_ports: tcp.clone(),
                udp_ports: BTreeSet::new(),
                storm_blackhole: false,
            },
            ResolvedAppPorts {
                app_id: "/Applications/Dropbox.app".into(),
                tcp_ports: tcp,
                udp_ports: udp,
                storm_blackhole: false,
            },
        ];

        let mut rules = HashMap::new();
        rules.insert(
            "/Applications/Google Chrome.app".into(),
            AppRule {
                app_id: "/Applications/Google Chrome.app".into(),
                download_limit_bps: Some(250_000),
                upload_limit_bps: None,
                blocked: false,
            },
        );
        rules.insert(
            "/Applications/Dropbox.app".into(),
            AppRule {
                app_id: "/Applications/Dropbox.app".into(),
                download_limit_bps: None,
                upload_limit_bps: None,
                blocked: true,
            },
        );

        let mut pipe_map = HashMap::new();
        pipe_map.insert("/Applications/Google Chrome.app".into(), (Some(200), None));

        let rendered = render_pf_ruleset(&ports, &rules, &pipe_map, (None, None), "en0");
        assert!(rendered.contains("dummynet in quick proto tcp from any to any port { 59281, 59282 } pipe 200"));
        assert!(rendered.contains("block return-rst out quick proto tcp from any port { 59281, 59282 } to any"));
        assert!(rendered.contains("block drop in quick proto tcp from any to any port { 59281, 59282 }"));
        assert!(rendered.contains("block return out quick proto udp from any port 5353 to any"));
        assert!(rendered.contains("block drop in quick proto udp from any to any port 5353"));
    }

    #[test]
    fn storm_blackhole_switches_blocked_app_to_silent_drop() {
        let mut tcp = BTreeSet::new();
        tcp.insert(61000);
        let ports = vec![ResolvedAppPorts {
            app_id: "bin:rogue".into(),
            tcp_ports: tcp,
            udp_ports: BTreeSet::new(),
            storm_blackhole: true,
        }];
        let mut rules = HashMap::new();
        rules.insert(
            "bin:rogue".into(),
            AppRule {
                app_id: "bin:rogue".into(),
                download_limit_bps: None,
                upload_limit_bps: None,
                blocked: true,
            },
        );
        let rendered = render_pf_ruleset(&ports, &rules, &HashMap::new(), (None, None), "en0");
        assert!(rendered.contains("block drop quick proto tcp from any to any port 61000"));
        assert!(rendered.contains("block drop quick proto tcp from any port 61000 to any"));
        assert!(!rendered.contains("return-rst"));
    }

    #[test]
    fn empty_ports_produces_empty_ruleset() {
        let ports = vec![ResolvedAppPorts {
            app_id: "bin:curl".into(),
            tcp_ports: BTreeSet::new(),
            udp_ports: BTreeSet::new(),
            storm_blackhole: false,
        }];
        let mut rules = HashMap::new();
        rules.insert(
            "bin:curl".into(),
            AppRule {
                app_id: "bin:curl".into(),
                download_limit_bps: Some(1_000_000),
                upload_limit_bps: None,
                blocked: false,
            },
        );
        let mut pipe_map = HashMap::new();
        pipe_map.insert("bin:curl".into(), (Some(200), None));

        assert_eq!(render_pf_ruleset(&ports, &rules, &pipe_map, (None, None), "en0"), "");
    }

    #[test]
    fn clearing_rule_removes_entry() {
        let mut eng = ShaperEngine::new(true);
        eng.set_rule(AppRule {
            app_id: "/Applications/Google Chrome.app".into(),
            download_limit_bps: Some(1_000_000),
            upload_limit_bps: None,
            blocked: false,
        });
        assert!(eng.rules.contains_key("/Applications/Google Chrome.app"));

        eng.set_rule(AppRule {
            app_id: "/Applications/Google Chrome.app".into(),
            download_limit_bps: None,
            upload_limit_bps: None,
            blocked: false,
        });
        assert!(!eng.rules.contains_key("/Applications/Google Chrome.app"));
    }

    #[test]
    fn bps_to_kbit_clamps_to_safe_32bit_dummynet_range() {
        assert_eq!(bps_to_kbit(0), 8);
        assert_eq!(bps_to_kbit(250_000_000), 2_000_000);
        assert_eq!(bps_to_kbit(262_144_000), 2_097_152);
        assert_eq!(bps_to_kbit(625_000_000), 2_100_000);
        assert_eq!(bps_to_kbit(u64::MAX), 2_100_000);
        assert!(bps_to_kbit(u64::MAX) * 1000 <= i32::MAX as u64);
    }

    #[test]
    fn set_rule_clamps_limits_to_max_limit_bps() {
        let mut eng = ShaperEngine::new(true);
        eng.set_rule(AppRule {
            app_id: "bin:iperf3".into(),
            download_limit_bps: Some(625_000_000),
            upload_limit_bps: Some(250_000_000),
            blocked: false,
        });
        let stored = eng.rules.get("bin:iperf3").expect("rule stored");
        assert_eq!(stored.download_limit_bps, Some(MAX_LIMIT_BPS));
        assert_eq!(stored.upload_limit_bps, Some(250_000_000));
    }

    #[test]
    fn pipe_queue_arg_scales_with_bandwidth() {
        assert_eq!(pipe_queue_arg(10_000), "50");
        assert_eq!(pipe_queue_arg(100_000), "256Kbytes");
        assert_eq!(pipe_queue_arg(500_000), "512Kbytes");
        assert_eq!(pipe_queue_arg(1_000_000), "960Kbytes");
        assert_eq!(pipe_queue_arg(2_000_000), "960Kbytes");
    }

    #[test]
    fn rendered_rules_pass_macos_pfctl_syntax_check() {
        let mut tcp1 = BTreeSet::new();
        tcp1.insert(51001);
        tcp1.insert(51002);
        let mut udp1 = BTreeSet::new();
        udp1.insert(52001);

        let mut tcp2 = BTreeSet::new();
        tcp2.insert(53001);
        let mut udp2 = BTreeSet::new();
        udp2.insert(53002);

        let mut tcp3 = BTreeSet::new();
        tcp3.insert(54001);

        let ports = vec![
            ResolvedAppPorts {
                app_id: "bin:throttled".into(),
                tcp_ports: tcp1,
                udp_ports: udp1,
                storm_blackhole: false,
            },
            ResolvedAppPorts {
                app_id: "bin:blocked_fast".into(),
                tcp_ports: tcp2,
                udp_ports: udp2,
                storm_blackhole: false,
            },
            ResolvedAppPorts {
                app_id: "bin:blocked_storm".into(),
                tcp_ports: tcp3,
                udp_ports: BTreeSet::new(),
                storm_blackhole: true,
            },
        ];

        let mut rules = HashMap::new();
        rules.insert(
            "bin:throttled".into(),
            AppRule {
                app_id: "bin:throttled".into(),
                download_limit_bps: Some(1_000_000),
                upload_limit_bps: Some(500_000),
                blocked: false,
            },
        );
        rules.insert(
            "bin:blocked_fast".into(),
            AppRule {
                app_id: "bin:blocked_fast".into(),
                download_limit_bps: None,
                upload_limit_bps: None,
                blocked: true,
            },
        );
        rules.insert(
            "bin:blocked_storm".into(),
            AppRule {
                app_id: "bin:blocked_storm".into(),
                download_limit_bps: None,
                upload_limit_bps: None,
                blocked: true,
            },
        );

        let mut pipe_map = HashMap::new();
        pipe_map.insert("bin:throttled".into(), (Some(200), Some(201)));

        let rendered = render_pf_ruleset(
            &ports,
            &rules,
            &pipe_map,
            (Some(PIPE_GLOBAL_DL), Some(PIPE_GLOBAL_UL)),
            "en0",
        );
        assert!(!rendered.is_empty());

        let mut child = Command::new("/sbin/pfctl")
            .args(["-nf", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("spawn /sbin/pfctl -nf -");
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(rendered.as_bytes()).expect("write ruleset");
        }
        let out = child.wait_with_output().expect("wait pfctl");
        assert!(
            out.status.success(),
            "pfctl -nf - rejected rendered ruleset:\n{rendered}\nstderr: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    #[test]
    fn renders_global_rules_scoped_to_primary_interface() {
        let rendered = render_pf_ruleset(
            &[],
            &HashMap::new(),
            &HashMap::new(),
            (Some(PIPE_GLOBAL_DL), Some(PIPE_GLOBAL_UL)),
            "en0",
        );
        assert!(rendered.contains("dummynet in on en0 proto tcp from any to any pipe 198"));
        assert!(rendered.contains("dummynet in on en0 proto udp from any to any pipe 198"));
        assert!(rendered.contains("dummynet out on en0 proto tcp from any to any pipe 199"));
        assert!(rendered.contains("dummynet out on en0 proto udp from any to any pipe 199"));
        assert!(!rendered.contains("lo0"));
    }

    #[test]
    fn global_iface_clause_falls_back_safely() {
        assert_eq!(pf_global_iface_clause("en0"), "on en0");
        assert_eq!(pf_global_iface_clause("en15"), "on en15");
        assert_eq!(pf_global_iface_clause("lo0"), "on ! lo0");
        assert_eq!(pf_global_iface_clause("--"), "on ! lo0");
        assert_eq!(pf_global_iface_clause(""), "on ! lo0");
        assert_eq!(pf_global_iface_clause("en0; drop"), "on ! lo0");
    }

    #[test]
    fn effective_app_pipe_bps_respects_global_cap() {
        assert_eq!(effective_app_pipe_bps(5_000_000, Some(2_000_000)), 2_000_000);
        assert_eq!(effective_app_pipe_bps(1_000_000, Some(2_000_000)), 1_000_000);
        assert_eq!(effective_app_pipe_bps(5_000_000, None), 5_000_000);
    }

    #[test]
    fn reset_all_clears_global_and_app_rules() {
        let mut eng = ShaperEngine::new(true);
        eng.set_rule(AppRule {
            app_id: "bin:curl".into(),
            download_limit_bps: Some(1_000_000),
            upload_limit_bps: None,
            blocked: false,
        });
        eng.set_global_rule(Some(5_000_000), Some(1_000_000));
        assert!(eng.has_global_rule());
        assert_eq!(eng.rules.len(), 1);

        eng.reset_all();
        assert!(!eng.has_global_rule());
        assert_eq!(eng.global_rule, None);
        assert!(eng.rules.is_empty());
    }

    #[test]
    fn prevents_blocking_self_app_id() {
        assert!(is_self_app_id("bin:nnshaperd"));
        assert!(is_self_app_id("bin:nnshaper"));
        assert!(is_self_app_id("/Applications/nnShaper.app"));
        assert!(is_self_app_id(" /Users/test/build/nnShaper.app "));
        assert!(!is_self_app_id("/Applications/Google Chrome.app"));
        assert!(!is_self_app_id("bin:curl"));

        let mut eng = ShaperEngine::new(true);
        eng.set_rule(AppRule {
            app_id: "/Applications/nnShaper.app".into(),
            download_limit_bps: None,
            upload_limit_bps: None,
            blocked: true,
        });
        assert!(!eng.rules.contains_key("/Applications/nnShaper.app"));

        eng.apply_persisted_state(PersistedState {
            version: STATE_SCHEMA_VERSION,
            enabled: true,
            rules: vec![AppRule {
                app_id: "bin:nnshaperd".into(),
                download_limit_bps: Some(1_000_000),
                upload_limit_bps: None,
                blocked: true,
            }],
            global_rule: None,
        });
        let stored = eng.rules.get("bin:nnshaperd").expect("limit preserved");
        assert!(!stored.blocked);
        assert_eq!(stored.download_limit_bps, Some(1_000_000));
    }
}
