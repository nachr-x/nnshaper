export type AppLanguage = "system" | "en" | "zh-Hans";
export type ResolvedLanguage = "en" | "zh-Hans";
export type SpeedUnit = "MB/s" | "Mbps";
export type AppFilterTab = "active" | "limited" | "blocked";
export type LimitDirection = "download" | "upload";

export interface AppRule {
  app_id: string;
  download_limit_bps: number | null;
  upload_limit_bps: number | null;
  blocked: boolean;
}

export interface SpeedPoint {
  rx_bps: number;
  tx_bps: number;
}

export interface AppTrafficEntry {
  app_id: string;
  name: string;
  bundle_path: string | null;
  rx_bps: number;
  tx_bps: number;
  session_rx_bytes: number;
  session_tx_bytes: number;
  pids: number[];
  active_ports_count: number;
  rule: AppRule | null;
  last_active_unix_ms: number;
}

export interface DaemonSnapshot {
  primary_interface: string;
  global_rx_bps: number;
  global_tx_bps: number;
  session_rx_bytes: number;
  session_tx_bytes: number;
  shaper_enabled: boolean;
  shaper_available: boolean;
  history: SpeedPoint[];
  apps: AppTrafficEntry[];
}

export interface SnapshotPayload {
  daemon_connected: boolean;
  snapshot: DaemonSnapshot;
}

export interface UiSettings {
  language: AppLanguage;
  speed_unit: SpeedUnit;
  noise_threshold: number;
  show_pill: boolean;
  pill_muted: boolean;
  hide_pill_in_fullscreen: boolean;
  pill_x: number | null;
  pill_y: number | null;
  launch_at_login: boolean;
}

export interface InitialState {
  payload: SnapshotPayload;
  settings: UiSettings;
  popover_pinned: boolean;
}

export interface ResolvedExe {
  app_id: string;
  name: string;
  bundle_path: string;
}
