pub const MIN_LIMIT_BPS: u64 = 1024;
pub const MAX_LIMIT_BPS: u64 = 262_500_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RateSpec {
    Clear,
    Limit(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisplayUnit {
    Bytes,
    Bits,
}

pub fn parse_rate_spec(input: &str) -> Result<RateSpec, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Rate cannot be empty. Specify e.g. 2MB, 500KB, 10Mbps, or 0.".to_string());
    }

    let lower = trimmed.to_ascii_lowercase();
    if matches!(lower.as_str(), "0" | "none" | "off" | "unlimited") {
        return Ok(RateSpec::Clear);
    }

    if trimmed.starts_with('-') {
        return Err(format!("Rate cannot be negative: '{trimmed}'."));
    }

    // Split leading numeric prefix (digits and at most one '.') from unit suffix
    let mut seen_dot = false;
    let mut split_idx = 0;
    for (idx, ch) in trimmed.char_indices() {
        if ch.is_ascii_digit() {
            split_idx = idx + ch.len_utf8();
        } else if ch == '.' && !seen_dot {
            seen_dot = true;
            split_idx = idx + ch.len_utf8();
        } else {
            break;
        }
    }

    let num_str = &trimmed[..split_idx];
    let unit_str = trimmed[split_idx..].trim();

    if num_str.is_empty() || num_str == "." {
        return Err(format!(
            "Invalid rate '{trimmed}'. Specify e.g. 2MB, 500KB, 10Mbps, or 0."
        ));
    }

    let value: f64 = num_str
        .parse()
        .map_err(|_| format!("Invalid numeric value in rate '{trimmed}'."))?;
    if !value.is_finite() || value < 0.0 {
        return Err(format!("Invalid numeric value in rate '{trimmed}'."));
    }

    if value == 0.0 {
        return Ok(RateSpec::Clear);
    }

    if unit_str.is_empty() {
        return Err(format!(
            "Missing unit for rate '{trimmed}'. Specify e.g. 2MB, 500KB, or 10Mbps (or 0 to remove limit)."
        ));
    }

    let bps_f64 = convert_to_bps(value, unit_str).ok_or_else(|| {
        format!(
            "Unknown unit '{unit_str}' in rate '{trimmed}'. Supported: B/s, KB/s, MB/s, GB/s, bps, Kbps, Mbps, Gbps (or K/M/G)."
        )
    })?;

    if !bps_f64.is_finite() || bps_f64 < 0.0 {
        return Err(format!("Rate is out of range: '{trimmed}'."));
    }

    if bps_f64 > (MAX_LIMIT_BPS as f64) {
        return Err("Rate exceeds maximum supported limit (250 MB/s / 2.1 Gbps).".to_string());
    }

    let bps = bps_f64.round() as u64;
    if bps < MIN_LIMIT_BPS {
        return Err(
            "Rate is below minimum supported limit (1 KB/s / 8 Kbps). Use '0' to remove limit or 'nnshaper block' to block traffic."
                .to_string(),
        );
    }
    if bps > MAX_LIMIT_BPS {
        return Err("Rate exceeds maximum supported limit (250 MB/s / 2.1 Gbps).".to_string());
    }

    Ok(RateSpec::Limit(bps))
}

fn convert_to_bps(value: f64, unit: &str) -> Option<f64> {
    // Mixed-case bit shorthand: Kb, Mb, Gb (and /s variants)
    match unit {
        "Kb" | "Kb/s" => return Some(value * 1_000.0 / 8.0),
        "Mb" | "Mb/s" => return Some(value * 1_000_000.0 / 8.0),
        "Gb" | "Gb/s" => return Some(value * 1_000_000_000.0 / 8.0),
        _ => {}
    }

    let lower = unit.to_ascii_lowercase();
    match lower.as_str() {
        // Bits per second (1000-based, divided by 8)
        "bps" | "bit" | "bit/s" => Some(value / 8.0),
        "kbps" | "kbit" | "kbit/s" => Some(value * 1_000.0 / 8.0),
        "mbps" | "mbit" | "mbit/s" => Some(value * 1_000_000.0 / 8.0),
        "gbps" | "gbit" | "gbit/s" => Some(value * 1_000_000_000.0 / 8.0),

        // Bytes per second (1024-based)
        "b" | "b/s" => Some(value),
        "k" | "k/s" | "kb" | "kb/s" => Some(value * 1024.0),
        "m" | "m/s" | "mb" | "mb/s" => Some(value * 1024.0 * 1024.0),
        "g" | "g/s" | "gb" | "gb/s" => Some(value * 1024.0 * 1024.0 * 1024.0),

        _ => None,
    }
}

pub fn format_rate_bytes(bps: u64) -> String {
    let val = bps as f64;
    if val < 1024.0 {
        format!("{bps} B/s")
    } else if val < 1024.0 * 1024.0 {
        format!("{:.0} KB/s", val / 1024.0)
    } else if val < 1024.0 * 1024.0 * 1024.0 {
        format!("{:.1} MB/s", val / (1024.0 * 1024.0))
    } else {
        format!("{:.2} GB/s", val / (1024.0 * 1024.0 * 1024.0))
    }
}

pub fn format_rate_bits(bps: u64) -> String {
    let bits = (bps as f64) * 8.0;
    if bits < 1_000.0 {
        format!("{:.0} bps", bits)
    } else if bits < 1_000_000.0 {
        format!("{:.0} Kbps", bits / 1_000.0)
    } else if bits < 1_000_000_000.0 {
        format!("{:.1} Mbps", bits / 1_000_000.0)
    } else {
        format!("{:.2} Gbps", bits / 1_000_000_000.0)
    }
}

pub fn format_rate(bps: u64, unit: DisplayUnit) -> String {
    match unit {
        DisplayUnit::Bytes => format_rate_bytes(bps),
        DisplayUnit::Bits => format_rate_bits(bps),
    }
}

pub fn format_rate_dual(bps: u64) -> String {
    format!("{} ({})", format_rate_bytes(bps), format_rate_bits(bps))
}

pub fn format_bytes(bytes: u64) -> String {
    let val = bytes as f64;
    let kb = 1024.0;
    let mb = kb * 1024.0;
    let gb = mb * 1024.0;
    let tb = gb * 1024.0;
    if val < kb {
        format!("{bytes} B")
    } else if val < mb {
        format!("{:.0} KB", val / kb)
    } else if val < gb {
        format!("{:.1} MB", val / mb)
    } else if val < tb {
        format!("{:.2} GB", val / gb)
    } else {
        format!("{:.2} TB", val / tb)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_clear_keywords() {
        for s in ["0", "0MB", "0.0kbps", "none", "NONE", "off", "unlimited", " Unlimited "] {
            assert_eq!(parse_rate_spec(s), Ok(RateSpec::Clear), "input={s}");
        }
    }

    #[test]
    fn parses_bytes_and_bits_with_case_distinction() {
        assert_eq!(parse_rate_spec("2MB"), Ok(RateSpec::Limit(2 * 1024 * 1024)));
        assert_eq!(parse_rate_spec("2mb"), Ok(RateSpec::Limit(2 * 1024 * 1024)));
        assert_eq!(parse_rate_spec("2M"), Ok(RateSpec::Limit(2 * 1024 * 1024)));
        assert_eq!(parse_rate_spec("2 m/s"), Ok(RateSpec::Limit(2 * 1024 * 1024)));
        assert_eq!(parse_rate_spec("500KB/s"), Ok(RateSpec::Limit(500 * 1024)));
        assert_eq!(parse_rate_spec("10Mbps"), Ok(RateSpec::Limit(1_250_000)));
        assert_eq!(parse_rate_spec("10mbps"), Ok(RateSpec::Limit(1_250_000)));
        assert_eq!(parse_rate_spec("2Mb"), Ok(RateSpec::Limit(250_000)));
        assert_eq!(parse_rate_spec("2Mb/s"), Ok(RateSpec::Limit(250_000)));
        assert_eq!(parse_rate_spec("800Kb"), Ok(RateSpec::Limit(100_000)));
        assert_eq!(parse_rate_spec("1.5mbit/s"), Ok(RateSpec::Limit(187_500)));
        assert_eq!(parse_rate_spec("1Gbps"), Ok(RateSpec::Limit(125_000_000)));
        assert_eq!(parse_rate_spec("1Gb"), Ok(RateSpec::Limit(125_000_000)));
        assert_eq!(parse_rate_spec("1024B/s"), Ok(RateSpec::Limit(1024)));
        assert_eq!(parse_rate_spec("8192bps"), Ok(RateSpec::Limit(1024)));
    }

    #[test]
    fn enforces_missing_unit_and_bounds() {
        assert!(parse_rate_spec("100").unwrap_err().contains("Missing unit"));
        assert!(parse_rate_spec("500B/s").unwrap_err().contains("below minimum"));
        assert!(parse_rate_spec("4Kbps").unwrap_err().contains("below minimum"));
        assert!(parse_rate_spec("300MB").unwrap_err().contains("exceeds maximum"));
        assert!(parse_rate_spec("3Gbps").unwrap_err().contains("exceeds maximum"));
        assert!(parse_rate_spec("-5MB").is_err());
        assert!(parse_rate_spec("5XB").is_err());
    }

    #[test]
    fn formats_rates_and_bytes() {
        assert_eq!(format_rate_bytes(0), "0 B/s");
        assert_eq!(format_rate_bytes(500 * 1024), "500 KB/s");
        assert_eq!(format_rate_bytes(2 * 1024 * 1024), "2.0 MB/s");
        assert_eq!(format_rate_bits(1_250_000), "10.0 Mbps");
        assert_eq!(format_rate_dual(2 * 1024 * 1024), "2.0 MB/s (16.8 Mbps)");
        assert_eq!(format_rate(500 * 1024, DisplayUnit::Bytes), "500 KB/s");
        assert_eq!(format_rate(1_250_000, DisplayUnit::Bits), "10.0 Mbps");
        assert_eq!(format_bytes(1536), "2 KB");
        assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
    }
}
