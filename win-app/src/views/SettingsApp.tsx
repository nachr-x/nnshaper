import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import {
  AppLanguage,
  InitialState,
  SnapshotPayload,
  SpeedUnit,
  UiSettings,
} from "../types";
import { resolveLanguage, strings } from "../i18n";

const NOISE_OPTIONS = [
  { val: 0, label: (l: "en" | "zh-Hans") => strings.noiseOff(l) },
  { val: 1024, label: () => "1 KB/s" },
  { val: 5120, label: () => "5 KB/s" },
  { val: 10240, label: () => "10 KB/s" },
];

export const SettingsApp: React.FC = () => {
  const [connected, setConnected] = useState(false);
  const [settings, setSettings] = useState<UiSettings>({
    language: "system",
    speed_unit: "MB/s",
    noise_threshold: 1024,
    show_pill: true,
    pill_x: null,
    pill_y: null,
    launch_at_login: false,
  });
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<string | null>(null);

  useEffect(() => {
    invoke<InitialState>("get_initial_state").then((init) => {
      setConnected(init.payload.daemon_connected);
      setSettings(init.settings);
    });
    const un1 = listen<SnapshotPayload>("nnshaper:snapshot", (e) =>
      setConnected(e.payload.daemon_connected)
    );
    const un2 = listen<UiSettings>("nnshaper:settings", (e) => setSettings(e.payload));
    return () => {
      un1.then((f) => f());
      un2.then((f) => f());
    };
  }, []);

  const lang = resolveLanguage(settings.language);

  const save = async (patch: Partial<UiSettings>) => {
    const next = { ...settings, ...patch };
    setSettings(next);
    try {
      const updated = await invoke<UiSettings>("update_settings", { settings: next });
      setSettings(updated);
    } catch (e) {
      setMessage(String(e));
    }
  };

  const handleInstall = async () => {
    setBusy(true);
    setMessage(null);
    try {
      await invoke("install_daemon");
      setMessage(strings.serviceInstalledOk(lang));
    } catch (e) {
      setMessage(String(e));
    } finally {
      setBusy(false);
    }
  };

  const handleUninstall = async () => {
    setBusy(true);
    setMessage(null);
    try {
      await invoke("uninstall_daemon");
      setMessage(strings.serviceUninstalledOk(lang));
    } catch (e) {
      setMessage(String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="settings-root">
      {/* Header */}
      <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
        <div
          style={{
            width: 36,
            height: 36,
            borderRadius: 8,
            background: "var(--surface-high)",
            display: "flex",
            alignItems: "center",
            justifyContent: "center",
          }}
        >
          <svg width="20" height="20" viewBox="0 0 24 24" fill="none">
            <path d="M8 19V5M8 5L4 9M8 5L12 9" stroke="var(--emerald-green)" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" />
            <path d="M16 5V19M16 19L12 15M16 19L20 15" stroke="var(--electric-blue)" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round" />
          </svg>
        </div>
        <div>
          <div style={{ fontSize: 16, fontWeight: 600 }}>{strings.settingsTitle(lang)}</div>
          <div style={{ fontSize: 11, color: "var(--on-surface-variant)" }}>
            {strings.settingsSubtitle(lang)}
          </div>
        </div>
      </div>

      <div className="divider" />

      {/* Daemon Service Card */}
      <div className="settings-card">
        <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
          <span style={{ fontSize: 13, fontWeight: 600 }}>
            {strings.serviceCardTitle(lang)}
          </span>
          <span
            style={{
              display: "inline-flex",
              alignItems: "center",
              gap: 5,
              fontSize: 11,
              fontWeight: 500,
              color: connected ? "var(--emerald-green)" : "var(--amber-throttle)",
            }}
          >
            <span
              className="dot"
              style={{
                background: connected ? "var(--emerald-green)" : "var(--amber-throttle)",
              }}
            />
            {connected ? strings.serviceRunning(lang) : strings.serviceNotRunning(lang)}
          </span>
        </div>

        <div style={{ fontSize: 11, lineHeight: 1.5, color: "var(--on-surface-variant)" }}>
          {strings.serviceDesc(lang)}
        </div>

        <div style={{ display: "flex", alignItems: "center", gap: 10 }}>
          <button
            className="inline-btn primary"
            style={{ padding: "6px 14px", fontSize: 12 }}
            disabled={busy}
            onClick={handleInstall}
          >
            {connected ? strings.reinstallService(lang) : strings.installService(lang)}
          </button>
          <button
            className="inline-btn danger"
            style={{ padding: "6px 12px", fontSize: 12 }}
            disabled={busy}
            onClick={handleUninstall}
          >
            {strings.uninstallService(lang)}
          </button>
          {busy && (
            <span style={{ fontSize: 11, color: "var(--on-surface-variant)" }}>...</span>
          )}
        </div>

        {message && (
          <div style={{ fontSize: 11, color: "var(--on-surface-variant)", userSelect: "text" }}>
            {message}
          </div>
        )}
      </div>

      {/* Preferences Card */}
      <div className="settings-card">
        <div className="pref-row">
          <div className="pref-title">{strings.languageTitle(lang)}</div>
          <select
            className="select-input"
            value={settings.language}
            onChange={(e) => save({ language: e.target.value as AppLanguage })}
          >
            <option value="system">{strings.langSystem(lang)}</option>
            <option value="en">English</option>
            <option value="zh-Hans">简体中文</option>
          </select>
        </div>

        <div className="divider" />

        <div className="pref-row">
          <div className="pref-title">{strings.speedUnitTitle(lang)}</div>
          <div className="segmented">
            {(["MB/s", "Mbps"] as SpeedUnit[]).map((u) => (
              <button
                key={u}
                className={`seg-btn ${settings.speed_unit === u ? "active" : ""}`}
                onClick={() => save({ speed_unit: u })}
              >
                {u}
              </button>
            ))}
          </div>
        </div>

        <div className="divider" />

        <div className="pref-row">
          <div>
            <div className="pref-title">{strings.noiseFilterTitle(lang)}</div>
            <div className="pref-desc">{strings.noiseFilterDesc(lang)}</div>
          </div>
          <div className="segmented">
            {NOISE_OPTIONS.map((opt) => (
              <button
                key={opt.val}
                className={`seg-btn ${settings.noise_threshold === opt.val ? "active" : ""}`}
                onClick={() => save({ noise_threshold: opt.val })}
              >
                {opt.label(lang)}
              </button>
            ))}
          </div>
        </div>

        <div className="divider" />

        <div className="pref-row">
          <div>
            <div className="pref-title">{strings.showPillTitle(lang)}</div>
            <div className="pref-desc">{strings.showPillDesc(lang)}</div>
          </div>
          <label className="switch">
            <input
              type="checkbox"
              checked={settings.show_pill}
              onChange={(e) => save({ show_pill: e.target.checked })}
            />
            <span className="slider-track" />
          </label>
        </div>

        <div className="divider" />

        <div className="pref-row">
          <div>
            <div className="pref-title">{strings.launchAtLoginTitle(lang)}</div>
            <div className="pref-desc">{strings.launchAtLoginDesc(lang)}</div>
          </div>
          <label className="switch">
            <input
              type="checkbox"
              checked={settings.launch_at_login}
              onChange={(e) => save({ launch_at_login: e.target.checked })}
            />
            <span className="slider-track" />
          </label>
        </div>
      </div>

      <div className="settings-footer">{strings.settingsFooter(lang)}</div>
    </div>
  );
};
