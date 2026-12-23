import React, { useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import {
  AppFilterTab,
  AppTrafficEntry,
  InitialState,
  ResolvedExe,
  SnapshotPayload,
  UiSettings,
} from "../types";
import { formatBytesTotal, formatRate } from "../format";
import { resolveLanguage, strings } from "../i18n";
import { Sparkline } from "../components/Sparkline";
import { AppRow } from "../components/AppRow";
import appIconUrl from "../assets/app-icon.png";

const DEFAULT_SETTINGS: UiSettings = {
  language: "system",
  speed_unit: "MB/s",
  noise_threshold: 1024,
  show_pill: true,
  pill_muted: false,
  hide_pill_in_fullscreen: true,
  pill_x: null,
  pill_y: null,
  launch_at_login: false,
};

export const PopoverApp: React.FC = () => {
  const [payload, setPayload] = useState<SnapshotPayload>({
    daemon_connected: false,
    snapshot: {
      primary_interface: "--",
      global_rx_bps: 0,
      global_tx_bps: 0,
      session_rx_bytes: 0,
      session_tx_bytes: 0,
      shaper_enabled: false,
      shaper_available: false,
      history: Array.from({ length: 60 }, () => ({ rx_bps: 0, tx_bps: 0 })),
      apps: [],
    },
  });
  const [settings, setSettings] = useState<UiSettings>(DEFAULT_SETTINGS);
  const [pinned, setPinned] = useState(false);
  const [tab, setTab] = useState<AppFilterTab>("active");
  const [query, setQuery] = useState("");
  const [expandedId, setExpandedId] = useState<string | null>(null);
  const [hoveredId, setHoveredId] = useState<string | null>(null);
  const [stagedApps, setStagedApps] = useState<AppTrafficEntry[]>([]);
  const frozenOrderRef = useRef<string[] | null>(null);

  useEffect(() => {
    invoke<InitialState>("get_initial_state").then((init) => {
      setPayload(init.payload);
      setSettings(init.settings);
      setPinned(init.popover_pinned);
    });
    const un1 = listen<SnapshotPayload>("nnshaper:snapshot", (e) => setPayload(e.payload));
    const un2 = listen<UiSettings>("nnshaper:settings", (e) => setSettings(e.payload));
    const un3 = listen<boolean>("nnshaper:pinned", (e) => setPinned(e.payload));
    return () => {
      un1.then((f) => f());
      un2.then((f) => f());
      un3.then((f) => f());
    };
  }, []);

  const lang = resolveLanguage(settings.language);
  const { snapshot, daemon_connected } = payload;
  const shaperAvailable = daemon_connected && snapshot.shaper_available;

  // Prune staged apps once they receive a real rule in daemon snapshot.
  useEffect(() => {
    const ruledKeys = new Set(
      snapshot.apps.filter((a) => a.rule != null).map((a) => a.app_id.toLowerCase())
    );
    setStagedApps((prev) => prev.filter((s) => !ruledKeys.has(s.app_id.toLowerCase())));
  }, [snapshot.apps]);

  const combinedApps = useMemo(() => {
    const existingKeys = new Set(snapshot.apps.map((a) => a.app_id.toLowerCase()));
    const extras = stagedApps.filter((s) => !existingKeys.has(s.app_id.toLowerCase()));
    return [...extras, ...snapshot.apps];
  }, [snapshot.apps, stagedApps]);

  const filteredApps = useMemo(() => {
    const q = query.trim().toLowerCase();
    const stagedKeys = new Set(stagedApps.map((s) => s.app_id.toLowerCase()));
    const base = combinedApps.filter((app) => {
      if (q && !app.name.toLowerCase().includes(q) && !app.app_id.toLowerCase().includes(q)) {
        return false;
      }
      if (tab === "active") return app.rx_bps > 0 || app.tx_bps > 0 || app.session_rx_bytes + app.session_tx_bytes > 0;
      if (tab === "limited") {
        const isLim =
          app.rule != null &&
          !app.rule.blocked &&
          (app.rule.download_limit_bps != null || app.rule.upload_limit_bps != null);
        return isLim || stagedKeys.has(app.app_id.toLowerCase());
      }
      return app.rule?.blocked === true || stagedKeys.has(app.app_id.toLowerCase());
    });

    if (hoveredId || expandedId) {
      if (!frozenOrderRef.current) {
        frozenOrderRef.current = base.map((a) => a.app_id);
      }
      const order = frozenOrderRef.current;
      return [...base].sort((a, b) => {
        const ia = order.indexOf(a.app_id);
        const ib = order.indexOf(b.app_id);
        if (ia === -1 && ib === -1) return 0;
        if (ia === -1) return 1;
        if (ib === -1) return -1;
        return ia - ib;
      });
    }
    frozenOrderRef.current = null;
    return base;
  }, [combinedApps, stagedApps, tab, query, hoveredId, expandedId]);

  const handleAddApps = async () => {
    if (!shaperAvailable) {
      invoke("open_settings_window");
      return;
    }
    const selected = await openDialog({
      multiple: true,
      filters: [{ name: "Executable", extensions: ["exe"] }],
    });
    if (!selected) return;
    const paths = Array.isArray(selected) ? selected : [selected];
    const resolved = await invoke<ResolvedExe[]>("resolve_exe_paths", { paths });
    if (resolved.length === 0) return;
    setQuery("");

    const existingById = new Map(
      snapshot.apps.map((a) => [a.app_id.toLowerCase(), a])
    );

    if (tab === "blocked") {
      setStagedApps([]);
      for (const item of resolved) {
        const existingRule = existingById.get(item.app_id.toLowerCase())?.rule ?? null;
        await invoke("set_rule", {
          appId: item.app_id,
          downloadLimitBps: existingRule?.download_limit_bps ?? null,
          uploadLimitBps: existingRule?.upload_limit_bps ?? null,
          blocked: true,
        });
      }
      setExpandedId(resolved.length === 1 ? resolved[0].app_id : null);
      return;
    }

    if (resolved.length === 1) {
      const existing = existingById.get(resolved[0].app_id.toLowerCase());
      if (existing?.rule != null) {
        setStagedApps([]);
        setTab(existing.rule.blocked ? "blocked" : "limited");
        setExpandedId(existing.app_id);
        return;
      }
    }

    const additions: AppTrafficEntry[] = [];
    for (const item of resolved) {
      const existing = existingById.get(item.app_id.toLowerCase());
      if (existing?.rule != null) continue;
      if (existing) {
        additions.push(existing);
      } else {
        additions.push({
          app_id: item.app_id,
          name: item.name,
          bundle_path: item.bundle_path,
          rx_bps: 0,
          tx_bps: 0,
          session_rx_bytes: 0,
          session_tx_bytes: 0,
          pids: [],
          active_ports_count: 0,
          rule: null,
          last_active_unix_ms: 0,
        });
      }
    }
    if (additions.length > 0) {
      setStagedApps((prev) => {
        const keys = new Set(prev.map((p) => p.app_id.toLowerCase()));
        return [...additions.filter((a) => !keys.has(a.app_id.toLowerCase())), ...prev];
      });
      setTab("limited");
      setExpandedId(additions[0].app_id);
    } else {
      setExpandedId(resolved[0].app_id);
    }
  };

  const applyRule = async (
    appId: string,
    dlBps: number | null,
    ulBps: number | null,
    blocked: boolean
  ) => {
    await invoke("set_rule", {
      appId,
      downloadLimitBps: dlBps,
      uploadLimitBps: ulBps,
      blocked,
    });
    if (!blocked && dlBps == null && ulBps == null) {
      setStagedApps((prev) => prev.filter((s) => s.app_id.toLowerCase() !== appId.toLowerCase()));
    }
  };

  const hasAnyRule = snapshot.apps.some((a) => a.rule != null);

  return (
    <div className="popover-root">
      {/* Header */}
      <div className="popover-header">
        <img
          src={appIconUrl}
          alt="nnShaper"
          draggable={false}
          style={{
            width: 32,
            height: 32,
            borderRadius: 7,
            flexShrink: 0,
            display: "block",
          }}
        />

        <div style={{ minWidth: 0 }}>
          <div className="app-title-row">
            <span className="app-title">nnShaper</span>
            <span className="iface-badge mono" title={snapshot.primary_interface}>
              {snapshot.primary_interface}
            </span>
          </div>
          {shaperAvailable ? (
            <div className="status-pill" style={{ color: snapshot.shaper_enabled ? "var(--emerald-green)" : "var(--on-surface-variant)" }}>
              <span
                className="dot"
                style={{ background: snapshot.shaper_enabled ? "var(--emerald-green)" : "var(--outline)" }}
              />
              <span>
                {snapshot.shaper_enabled ? strings.statusActive(lang) : strings.statusPaused(lang)}
              </span>
            </div>
          ) : (
            <button
              className="status-pill"
              style={{ color: "var(--amber-throttle)" }}
              onClick={() => invoke("open_settings_window")}
            >
              <span className="dot" style={{ background: "var(--amber-throttle)" }} />
              <span>{strings.statusMonitorOnly(lang)}</span>
            </button>
          )}
        </div>

        <div style={{ flex: 1 }} />

        <div style={{ display: "flex", alignItems: "center", gap: 4 }}>
          <label className="switch" style={{ marginRight: 2 }}>
            <input
              type="checkbox"
              checked={daemon_connected && snapshot.shaper_enabled}
              disabled={!shaperAvailable}
              onChange={(e) => invoke("set_enabled", { enabled: e.target.checked })}
            />
            <span className="slider-track" />
          </label>

          <button
            className={`icon-btn ${pinned ? "active" : ""}`}
            title={strings.pinHelp(pinned, lang)}
            onClick={() => invoke("set_popover_pinned", { pinned: !pinned })}
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill={pinned ? "currentColor" : "none"} stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
              <path d="M12 17v5" />
              <path d="M9 10.76a2 2 0 0 1-1.11 1.79l-1.78.9A2 2 0 0 0 5 15.24V17h14v-1.76a2 2 0 0 0-1.11-1.79l-1.78-.9A2 2 0 0 1 15 10.76V6h1a2 2 0 0 0 0-4H8a2 2 0 0 0 0 4h1z" />
            </svg>
          </button>

          <button
            className="icon-btn"
            title={strings.openStatsHelp(lang)}
            onClick={() => invoke("open_stats_window")}
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
              <line x1="18" y1="20" x2="18" y2="10" />
              <line x1="12" y1="20" x2="12" y2="4" />
              <line x1="6" y1="20" x2="6" y2="14" />
            </svg>
          </button>

          <button
            className="icon-btn"
            title={strings.settingsHelp(lang)}
            onClick={() => invoke("open_settings_window")}
          >
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2" strokeLinecap="round" strokeLinejoin="round">
              <circle cx="12" cy="12" r="3" />
              <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 1 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 1 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 1 1-2.83-2.83l.06-.06a1.65 1.65 0 0 0 .33-1.82 1.65 1.65 0 0 0-1.51-1H3a2 2 0 1 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 1 1 2.83-2.83l.06.06a1.65 1.65 0 0 0 1.82.33H9a1.65 1.65 0 0 0 1-1.51V3a2 2 0 1 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 1 1 2.83 2.83l-.06.06a1.65 1.65 0 0 0-.33 1.82V9c.26.604.852.997 1.51 1H21a2 2 0 1 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z" />
            </svg>
          </button>
        </div>
      </div>

      {/* Overview Card */}
      <div className="overview-card">
        <div className="speed-row">
          <div>
            <div className="speed-label">
              <span className="dot" style={{ background: "var(--electric-blue)" }} />
              {strings.download(lang)}
            </div>
            <div className="speed-val mono" style={{ color: "var(--electric-blue)" }}>
              ↓ {formatRate(snapshot.global_rx_bps, settings.speed_unit)}
            </div>
          </div>
          <div style={{ textAlign: "right" }}>
            <div className="speed-label" style={{ justifyContent: "flex-end" }}>
              <span className="dot" style={{ background: "var(--emerald-green)" }} />
              {strings.upload(lang)}
            </div>
            <div className="speed-val mono" style={{ color: "var(--emerald-green)" }}>
              ↑ {formatRate(snapshot.global_tx_bps, settings.speed_unit)}
            </div>
          </div>
        </div>
        <Sparkline history={snapshot.history} lang={lang} />
      </div>

      {/* Filter Row */}
      <div className="filter-row">
        <div className="segmented">
          {(["active", "limited", "blocked"] as AppFilterTab[]).map((t) => (
            <button
              key={t}
              className={`seg-btn ${tab === t ? "active" : ""}`}
              onClick={() => setTab(t)}
            >
              {t === "active"
                ? strings.tabActive(lang)
                : t === "limited"
                ? strings.tabLimited(lang)
                : strings.tabBlocked(lang)}
            </button>
          ))}
        </div>
        <div className="search-wrap">
          <svg
            className="search-icon"
            width="11"
            height="11"
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="2.4"
            strokeLinecap="round"
            strokeLinejoin="round"
          >
            <circle cx="11" cy="11" r="7" />
            <line x1="20" y1="20" x2="16.2" y2="16.2" />
          </svg>
          <input
            className="search-input"
            placeholder={strings.searchPlaceholder(lang)}
            value={query}
            onChange={(e) => setQuery(e.target.value)}
          />
        </div>
        <button
          className="icon-btn"
          style={{
            background: "var(--surface-lowest)",
            borderColor: "var(--outline-variant)",
            flexShrink: 0,
          }}
          title={strings.addAppTitle(lang)}
          onClick={handleAddApps}
        >
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.4" strokeLinecap="round">
            <line x1="12" y1="5" x2="12" y2="19" />
            <line x1="5" y1="12" x2="19" y2="12" />
          </svg>
        </button>
      </div>

      {/* App List */}
      <div className="app-list">
        {filteredApps.length === 0 ? (
          <div className="empty-state">
            <span>
              {query.trim()
                ? strings.noMatchingApps(query.trim(), lang)
                : tab === "active"
                ? shaperAvailable
                  ? strings.emptyActive(lang)
                  : strings.emptyActiveMonitorOnly(lang)
                : tab === "limited"
                ? strings.emptyLimited(lang)
                : strings.emptyBlocked(lang)}
            </span>
            {tab !== "active" && !query.trim() && (
              <button className="inline-btn" onClick={handleAddApps}>
                + {strings.addAppTitle(lang)}
              </button>
            )}
          </div>
        ) : (
          filteredApps.map((app) => (
            <AppRow
              key={app.app_id}
              app={app}
              lang={lang}
              speedUnit={settings.speed_unit}
              isExpanded={expandedId === app.app_id}
              isStagedPreset={
                stagedApps.some((s) => s.app_id.toLowerCase() === app.app_id.toLowerCase()) &&
                app.rule == null
              }
              shaperAvailable={shaperAvailable}
              onHoverChange={(h) =>
                setHoveredId((cur) => (h ? app.app_id : cur === app.app_id ? null : cur))
              }
              onToggleExpand={() =>
                setExpandedId((cur) => (cur === app.app_id ? null : app.app_id))
              }
              onApplyRule={(dl, ul, blk) => applyRule(app.app_id, dl, ul, blk)}
            />
          ))
        )}
      </div>

      {/* Footer */}
      <div className="popover-footer">
        <button
          className="footer-session-btn mono"
          title={strings.openStatsHelp(lang)}
          onClick={() => invoke("open_stats_window")}
        >
          {strings.sessionPrefix(lang)} ↓{formatBytesTotal(snapshot.session_rx_bytes)} ↑
          {formatBytesTotal(snapshot.session_tx_bytes)}
        </button>
        <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
          {hasAnyRule && shaperAvailable && (
            <button
              className="inline-btn danger"
              style={{ padding: "2px 7px", fontSize: 10.5 }}
              onClick={() => invoke("reset_all")}
            >
              {strings.resetAll(lang)}
            </button>
          )}
          <button
            className="icon-btn danger"
            title={strings.quit(lang)}
            onClick={() => invoke("quit_app")}
          >
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="2.2" strokeLinecap="round" strokeLinejoin="round">
              <path d="M18.36 6.64a9 9 0 1 1-12.73 0" />
              <line x1="12" y1="2" x2="12" y2="12" />
            </svg>
          </button>
        </div>
      </div>
    </div>
  );
};
