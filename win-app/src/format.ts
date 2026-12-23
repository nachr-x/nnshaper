import { SpeedUnit } from "./types";

export function formatRate(bytesPerSec: number, unit: SpeedUnit = "MB/s"): string {
  if (unit === "MB/s") {
    if (bytesPerSec <= 0) return "0 B/s";
    if (bytesPerSec < 1024) return `${Math.round(bytesPerSec)} B/s`;
    if (bytesPerSec < 1024 * 1024) return `${Math.round(bytesPerSec / 1024)} KB/s`;
    if (bytesPerSec < 1024 * 1024 * 1024) return `${(bytesPerSec / (1024 * 1024)).toFixed(1)} MB/s`;
    return `${(bytesPerSec / (1024 * 1024 * 1024)).toFixed(2)} GB/s`;
  } else {
    if (bytesPerSec <= 0) return "0 bps";
    const bits = bytesPerSec * 8;
    if (bits < 1_000) return `${Math.round(bits)} bps`;
    if (bits < 1_000_000) return `${Math.round(bits / 1_000)} Kbps`;
    if (bits < 1_000_000_000) return `${(bits / 1_000_000).toFixed(1)} Mbps`;
    return `${(bits / 1_000_000_000).toFixed(2)} Gbps`;
  }
}

export interface FormattedRateParts {
  value: string;
  unit: string;
  active: boolean;
}

export function formatCompactPillParts(
  bytesPerSec: number,
  unit: SpeedUnit,
  threshold: number
): FormattedRateParts {
  const effective = bytesPerSec < threshold ? 0 : bytesPerSec;
  if (unit === "MB/s") {
    if (effective <= 0) return { value: "0.0", unit: "KB/s", active: false };
    if (effective < 1024) return { value: `${Math.round(effective)}`, unit: "B/s", active: true };
    if (effective < 1024 * 1024) {
      return { value: `${Math.round(effective / 1024)}`, unit: "KB/s", active: true };
    }
    if (effective < 1024 * 1024 * 1024) {
      return { value: `${(effective / (1024 * 1024)).toFixed(1)}`, unit: "MB/s", active: true };
    }
    return {
      value: `${(effective / (1024 * 1024 * 1024)).toFixed(1)}`,
      unit: "GB/s",
      active: true,
    };
  } else {
    if (effective <= 0) return { value: "0.0", unit: "Kb/s", active: false };
    const bits = effective * 8;
    if (bits < 1_000) return { value: `${Math.round(bits)}`, unit: "bps", active: true };
    if (bits < 1_000_000) return { value: `${Math.round(bits / 1_000)}`, unit: "Kb/s", active: true };
    if (bits < 1_000_000_000) {
      return { value: `${(bits / 1_000_000).toFixed(1)}`, unit: "Mb/s", active: true };
    }
    return { value: `${(bits / 1_000_000_000).toFixed(1)}`, unit: "Gb/s", active: true };
  }
}

export function formatCompactPillRate(
  bytesPerSec: number,
  unit: SpeedUnit,
  threshold: number
): string {
  const parts = formatCompactPillParts(bytesPerSec, unit, threshold);
  return `${parts.value} ${parts.unit}`;
}

export function formatBytesTotal(bytes: number): string {
  if (bytes < 1024) return `${Math.round(bytes)} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  if (bytes < 1024 * 1024 * 1024) return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  return `${(bytes / (1024 * 1024 * 1024)).toFixed(2)} GB`;
}

export function formatLimitBadgeRate(bps: number, unit: SpeedUnit): string {
  if (unit === "MB/s") {
    if (bps < 1024 * 1024) return `${Math.round(bps / 1024)} KB/s`;
    const mb = bps / (1024 * 1024);
    return Number.isInteger(mb) ? `${mb} MB/s` : `${mb.toFixed(1)} MB/s`;
  } else {
    const mbps = (bps * 8) / 1_000_000;
    if (mbps < 1) return `${Math.round((bps * 8) / 1_000)} Kbps`;
    return Number.isInteger(mbps) ? `${mbps} Mbps` : `${mbps.toFixed(1)} Mbps`;
  }
}

// 4-segment piecewise linear slider scale matching macOS ThrottleScale exactly
const T0 = 0.0;
const T1 = 0.22;
const T2 = 0.58;
const T3 = 0.80;
const T4 = 0.94;
const UNLIMITED_T = 0.98;

function breakpoints(unit: SpeedUnit): [number, number, number, number, number] {
  if (unit === "MB/s") {
    return [
      100 * 1024,
      1024 * 1024,
      20 * 1024 * 1024,
      100 * 1024 * 1024,
      250 * 1024 * 1024,
    ];
  }
  return [1_000_000, 10_000_000, 100_000_000, 500_000_000, 2_000_000_000];
}

export function bpsFromSlider(t: number, unit: SpeedUnit): number | null {
  if (t >= UNLIMITED_T) return null;
  const [v0, v1, v2, v3, v4] = breakpoints(unit);
  const ct = Math.max(T0, Math.min(T4, t));
  let raw: number;
  if (ct <= T1) raw = v0 + (v1 - v0) * ((ct - T0) / (T1 - T0));
  else if (ct <= T2) raw = v1 + (v2 - v1) * ((ct - T1) / (T2 - T1));
  else if (ct <= T3) raw = v2 + (v3 - v2) * ((ct - T2) / (T3 - T2));
  else raw = v3 + (v4 - v3) * ((ct - T3) / (T4 - T3));

  if (unit === "MB/s") {
    let step: number;
    if (raw < 1024 * 1024) step = 50 * 1024;
    else if (raw < 5 * 1024 * 1024) step = 512 * 1024;
    else if (raw < 20 * 1024 * 1024) step = 1024 * 1024;
    else if (raw < 100 * 1024 * 1024) step = 5 * 1024 * 1024;
    else step = 10 * 1024 * 1024;
    let rounded = Math.round(raw / step) * step;
    if (raw < 1024 * 1024 && rounded >= 1000 * 1024) rounded = 1024 * 1024;
    return Math.round(Math.max(v0, Math.min(v4, rounded)));
  } else {
    let bitStep: number;
    if (raw < 10_000_000) bitStep = 500_000;
    else if (raw < 100_000_000) bitStep = 5_000_000;
    else if (raw < 500_000_000) bitStep = 10_000_000;
    else bitStep = 50_000_000;
    const roundedBits = Math.max(v0, Math.min(v4, Math.round(raw / bitStep) * bitStep));
    return Math.round(roundedBits / 8);
  }
}

export function sliderFromBps(bps: number | null | undefined, unit: SpeedUnit): number {
  if (bps == null) return 1.0;
  const [v0, v1, v2, v3, v4] = breakpoints(unit);
  const v = unit === "MB/s" ? bps : bps * 8;
  if (v <= v0) return T0;
  if (v >= v4) return T4;
  if (v <= v1) return T0 + ((v - v0) / (v1 - v0)) * (T1 - T0);
  if (v <= v2) return T1 + ((v - v1) / (v2 - v1)) * (T2 - T1);
  if (v <= v3) return T2 + ((v - v2) / (v3 - v2)) * (T3 - T2);
  return T3 + ((v - v3) / (v4 - v3)) * (T4 - T3);
}

export function presetOptions(unit: SpeedUnit): { label: string; bps: number | null }[] {
  if (unit === "MB/s") {
    return [
      { label: "250 KB/s", bps: 250 * 1024 },
      { label: "1 MB/s", bps: 1024 * 1024 },
      { label: "5 MB/s", bps: 5 * 1024 * 1024 },
      { label: "20 MB/s", bps: 20 * 1024 * 1024 },
      { label: "∞", bps: null },
    ];
  }
  return [
    { label: "2 Mbps", bps: 250_000 },
    { label: "10 Mbps", bps: 1_250_000 },
    { label: "50 Mbps", bps: 6_250_000 },
    { label: "200 Mbps", bps: 25_000_000 },
    { label: "∞", bps: null },
  ];
}

export type CustomRateParseResult =
  | { kind: "unlimited" }
  | { kind: "valid"; bps: number }
  | { kind: "invalid" }
  | { kind: "exceedsMax"; maxLabel: string };

export function parseCustomRateInput(text: string, unit: SpeedUnit): CustomRateParseResult {
  const cleaned = text.trim().toLowerCase();
  if (
    !cleaned ||
    cleaned === "0" ||
    cleaned === "none" ||
    cleaned === "unlimited" ||
    cleaned === "off" ||
    cleaned === "无限制" ||
    cleaned === "不限速"
  ) {
    return { kind: "unlimited" };
  }
  const m = cleaned.match(/^(\d+(?:\.\d+)?)\s*([a-z/]*)$/);
  if (!m) return { kind: "invalid" };
  const num = parseFloat(m[1]);
  if (!Number.isFinite(num) || num <= 0) return { kind: "invalid" };
  const suffix = m[2];
  let bps: number;
  if (suffix === "" || suffix === (unit === "MB/s" ? "mb/s" : "mbps")) {
    bps = unit === "MB/s" ? num * 1024 * 1024 : (num * 1_000_000) / 8;
  } else if (suffix === "kb/s" || suffix === "kb" || suffix === "k") {
    bps = num * 1024;
  } else if (suffix === "mb/s" || suffix === "mb" || suffix === "m") {
    bps = num * 1024 * 1024;
  } else if (suffix === "gb/s" || suffix === "gb" || suffix === "g") {
    bps = num * 1024 * 1024 * 1024;
  } else if (suffix === "kbps") {
    bps = (num * 1_000) / 8;
  } else if (suffix === "mbps") {
    bps = (num * 1_000_000) / 8;
  } else if (suffix === "gbps") {
    bps = (num * 1_000_000_000) / 8;
  } else if (suffix === "b/s" || suffix === "b") {
    bps = num;
  } else {
    return { kind: "invalid" };
  }
  if (!Number.isFinite(bps)) return { kind: "invalid" };
  const maxBps = unit === "MB/s" ? 250 * 1024 * 1024 : 250_000_000;
  const maxLabel = unit === "MB/s" ? "250 MB/s" : "2000 Mbps";
  const rounded = Math.round(bps);
  if (rounded > maxBps) {
    return { kind: "exceedsMax", maxLabel };
  }
  return { kind: "valid", bps: Math.max(1024, rounded) };
}

export type BlockProtection = "none" | "critical" | "self";

const CRITICAL_WIN_SYSTEM_EXE_RE =
  /^[a-z]:\\windows\\system32\\(svchost|lsass|services|wininit|csrss|smss|winlogon)\.exe$/;

export function getBlockProtection(appId: string): BlockProtection {
  const norm = appId
    .trim()
    .replace(/\//g, "\\")
    .replace(/^\\\\\?\\/, "")
    .toLowerCase();
  const base = norm.split("\\").pop() ?? norm;
  if (base === "nnshaperd.exe" || base === "nnshaper-win.exe") {
    return "self";
  }
  if (CRITICAL_WIN_SYSTEM_EXE_RE.test(norm)) {
    return "critical";
  }
  return "none";
}
