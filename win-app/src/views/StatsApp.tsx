import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { save as saveDialog } from "@tauri-apps/plugin-dialog";
import {
  AppStatsEntry,
  InitialState,
  SnapshotPayload,
  StatsRange,
  StatsSortField,
  TrafficStatsResponse,
  UiSettings,
} from "../types";
import { formatBytesTotal } from "../format";
import { resolveLanguage, strings } from "../i18n";
import { StatsChart } from "../components/StatsChart";

const RANGES: StatsRange[] = ["today", "days7", "days30", "this_month", "months12", "all_time"];
const SORTS: StatsSortField[] = ["total", "download", "upload"];

function csvEscape(value: string): string {
  if (/[",\r\n]/.test(value)) {
    return `"${value.replace(/"/g, '""')}"`;
  }
  return value;
}

function sanitizeFilename(name: string): string {
  const cleaned = name.replace(/[^a-zA-Z0-9_-]+/g, "-").replace(/^-+|-+$/g, "");
  return cleaned ? cleaned.slice(0, 40) : "app";
}

export const StatsApp: React.FC = () => {
  const [settings, setSettings] = useState<UiSettings>({
    language: "system",
    speed_unit: "MB/s",
    noise_threshold: 1024,
    show_pill: true,
    pill_muted: false,
    hide_pill_in_fullscreen: true,
    pill_x: null,
    pill_y: null,
    launch_at_login: false,
  });
  const [daemonConnected, setDaemonConnected] = useState(false);
  const [range, setRange] = useState<StatsRange>("today");
  const [selectedAppKey, setSelectedAppKey] = useState<string | null>(null);
  const [sortBy, setSortBy] = useState<StatsSortField>("total");
  const [search, setSearch] = useState("");
  const [stats, setStats] = useState<TrafficStatsResponse | null>(null);
  const [hoveredIdx, setHoveredIdx] = useState<number | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState(false);
  const [confirmClear, setConfirmClear] = useState(false);
  const [windowActive, setWindowActive] = useState(true);
  const [icons, setIcons] = useState<Record<string, string | null>>({});
  const [exportNotice, setExportNotice] = useState<{ text: string; isError: boolean } | null>(null);

  const reqTokenRef = useRef(0);
  const iconRequestedRef = useRef<Set<string>>(new Set());
  const noticeTimerRef = useRef<number | null>(null);

  const lang = resolveLanguage(settings.language);

  const fetchStats = useCallback(
    async (targetRange: StatsRange, targetAppKey: string | null, silent = false) => {
      const token = ++reqTokenRef.current;
      if (!silent) setLoading(true);
      try {
        const res = await invoke<TrafficStatsResponse>("get_traffic_stats", {
          range: targetRange,
          appKey: targetAppKey,
          topN: 100,
        });
        if (token !== reqTokenRef.current) return;
        setStats(res);
        setDaemonConnected(true);
        setError(false);
      } catch {
        if (token !== reqTokenRef.current) return;
        setError(true);
      } finally {
        if (token === reqTokenRef.current) {
          setLoading(false);
        }
      }
    },
    []
  );

  useEffect(() => {
    invoke<InitialState>("get_initial_state").then((init) => {
      setSettings(init.settings);
      setDaemonConnected(init.payload.daemon_connected);
    });
    const un1 = listen<UiSettings>("nnshaper:settings", (e) => setSettings(e.payload));
    const un2 = listen<SnapshotPayload>("nnshaper:snapshot", (e) =>
      setDaemonConnected(e.payload.daemon_connected)
    );
    const un3 = listen("nnshaper:stats-opened", () => {
      setWindowActive(true);
    });
    const un4 = listen("nnshaper:stats-closed", () => {
      setWindowActive(false);
      setHoveredIdx(null);
    });
    const onVis = () => {
      setWindowActive(document.visibilityState === "visible");
    };
    document.addEventListener("visibilitychange", onVis);
    return () => {
      un1.then((f) => f());
      un2.then((f) => f());
      un3.then((f) => f());
      un4.then((f) => f());
      document.removeEventListener("visibilitychange", onVis);
    };
  }, []);

  // Fetch immediately on open or filter change, and auto-refresh every 5s while visible.
  useEffect(() => {
    if (!windowActive) return;
    fetchStats(range, selectedAppKey, false);
    const id = window.setInterval(() => {
      fetchStats(range, selectedAppKey, true);
    }, 5000);
    return () => window.clearInterval(id);
  }, [windowActive, range, selectedAppKey, fetchStats]);

  // Lazy-load app icons once per executable path.
  useEffect(() => {
    if (!stats?.apps) return;
    for (const app of stats.apps) {
      const p = app.bundle_path;
      if (!p || iconRequestedRef.current.has(p)) continue;
      iconRequestedRef.current.add(p);
      invoke<string | null>("get_app_icon", { path: p })
        .then((url) => {
          setIcons((prev) => ({ ...prev, [p]: url }));
        })
        .catch(() => {
          setIcons((prev) => ({ ...prev, [p]: null }));
        });
    }
  }, [stats?.apps]);

  const filteredApps = useMemo(() => {
    const list = stats?.apps ?? [];
    const q = search.trim().toLowerCase();
    const matched = q
      ? list.filter(
          (a) =>
            a.name.toLowerCase().includes(q) ||
            a.app_id.toLowerCase().includes(q) ||
            a.app_key.toLowerCase().includes(q)
        )
      : list;
    return [...matched].sort((a, b) => {
      const av =
        sortBy === "download"
          ? a.rx_bytes
          : sortBy === "upload"
          ? a.tx_bytes
          : a.rx_bytes + a.tx_bytes;
      const bv =
        sortBy === "download"
          ? b.rx_bytes
          : sortBy === "upload"
          ? b.tx_bytes
          : b.rx_bytes + b.tx_bytes;
      if (av !== bv) return bv - av;
      return a.name.toLowerCase().localeCompare(b.name.toLowerCase());
    });
  }, [stats?.apps, search, sortBy]);

  const appDisplayName = (a: AppStatsEntry) =>
    a.app_key === "system:other" ? strings.statsOtherProcesses(lang) : a.name;

  const selectedDisplayName = useMemo(() => {
    if (!selectedAppKey) return strings.statsAllApps(lang);
    if (selectedAppKey === "system:other") return strings.statsOtherProcesses(lang);
    return stats?.selected_app_name ?? selectedAppKey;
  }, [selectedAppKey, stats?.selected_app_name, lang]);

  const rangeLabel = (r: StatsRange) =>
    r === "today"
      ? strings.statsRangeToday(lang)
      : r === "days7"
      ? strings.statsRangeDays7(lang)
      : r === "days30"
      ? strings.statsRangeDays30(lang)
      : r === "this_month"
      ? strings.statsRangeThisMonth(lang)
      : r === "months12"
      ? strings.statsRangeMonths12(lang)
      : strings.statsRangeAllTime(lang);

  const showNotice = (text: string, isError: boolean) => {
    if (noticeTimerRef.current !== null) {
      window.clearTimeout(noticeTimerRef.current);
    }
    setExportNotice({ text, isError });
    noticeTimerRef.current = window.setTimeout(() => {
      setExportNotice(null);
      noticeTimerRef.current = null;
    }, 3000);
  };

  useEffect(() => {
    return () => {
      if (noticeTimerRef.current !== null) {
        window.clearTimeout(noticeTimerRef.current);
      }
    };
  }, []);

  const handleExportCsv = async () => {
    if (!stats) return;
    const todayStr = new Date().toISOString().slice(0, 10);
    const rangeKey = stats.range;
    let defaultName = `nnshaper-stats-${rangeKey}-${todayStr}.csv`;
    let lines: string[];

    if (selectedAppKey) {
      const appName = selectedDisplayName;
      lines = [
        "App Name,Period,Download (Bytes),Upload (Bytes),Total (Bytes),Download,Upload,Total",
      ];
      for (const b of stats.buckets) {
        const period =
          stats.granularity === "hour" ? `${b.bucket_key.replace("T", " ")}:00` : b.bucket_key;
        const tot = b.rx_bytes + b.tx_bytes;
        lines.push(
          [
            csvEscape(appName),
            csvEscape(period),
            String(b.rx_bytes),
            String(b.tx_bytes),
            String(tot),
            csvEscape(formatBytesTotal(b.rx_bytes)),
            csvEscape(formatBytesTotal(b.tx_bytes)),
            csvEscape(formatBytesTotal(tot)),
          ].join(",")
        );
      }
      defaultName = `nnshaper-stats-${sanitizeFilename(appName)}-${rangeKey}-${todayStr}.csv`;
    } else {
      const denom = Math.max(stats.apps_total_rx_bytes + stats.apps_total_tx_bytes, 1);
      lines = [
        "Range,App Name,App ID,Download (Bytes),Upload (Bytes),Total (Bytes),Download,Upload,Total,Share (%)",
      ];
      for (const app of filteredApps) {
        const appName = appDisplayName(app);
        const tot = app.rx_bytes + app.tx_bytes;
        const share = ((tot / denom) * 100).toFixed(2);
        lines.push(
          [
            csvEscape(rangeKey),
            csvEscape(appName),
            csvEscape(app.app_id),
            String(app.rx_bytes),
            String(app.tx_bytes),
            String(tot),
            csvEscape(formatBytesTotal(app.rx_bytes)),
            csvEscape(formatBytesTotal(app.tx_bytes)),
            csvEscape(formatBytesTotal(tot)),
            share,
          ].join(",")
        );
      }
    }

    try {
      const target = await saveDialog({
        title: strings.statsExportCsv(lang),
        defaultPath: defaultName,
        filters: [{ name: "CSV", extensions: ["csv"] }],
      });
      if (!target) return;
      await invoke("write_csv_file", {
        path: target,
        content: lines.join("\n") + "\n",
      });
      showNotice(strings.statsExportSuccess(lang), false);
    } catch {
      showNotice(strings.statsExportFailed(lang), true);
    }
  };

  const sortLabel = (s: StatsSortField) =>
    s === "total"
      ? strings.statsSortTotal(lang)
      : s === "download"
      ? strings.download(lang)
      : strings.upload(lang);

  const handleConfirmClear = async () => {
    setConfirmClear(false);
    setLoading(true);
    try {
      await invoke("clear_traffic_history", { appKey: selectedAppKey });
      if (selectedAppKey) {
        setSelectedAppKey(null);
        await fetchStats(range, null, false);
      } else {
        await fetchStats(range, null, false);
      }
    } catch {
      setError(true);
      setLoading(false);
    }
  };

  const buckets = stats?.buckets ?? [];
  const hoveredBucket =
    hoveredIdx !== null && hoveredIdx >= 0 && hoveredIdx < buckets.length
      ? buckets[hoveredIdx]
      : null;

  const totalRx = stats?.total_rx_bytes ?? 0;
  const totalTx = stats?.total_tx_bytes ?? 0;
  const totalAll = totalRx + totalTx;
  const appsTotalAll = Math.max(
    (stats?.apps_total_rx_bytes ?? 0) + (stats?.apps_total_tx_bytes ?? 0),
    1
  );

  return (
    <div className="stats-root">
      {/* Toolbar */}
      <div className="stats-toolbar">
        <div className="segmented">
          {RANGES.map((r) => (
            <button
              key={r}
              className={`seg-btn ${range === r ? "active" : ""}`}
              onClick={() => {
                setRange(r);
                setHoveredIdx(null);
              }}
            >
              {rangeLabel(r)}
            </button>
          ))}
        </div>

        <div style={{ flex: 1 }} />

        <button
          className="inline-btn"
          disabled={loading}
          onClick={() => fetchStats(range, selectedAppKey, false)}
        >
          {strings.statsRefresh(lang)}
        </button>

        <button
          className="inline-btn"
          disabled={!stats}
          onClick={handleExportCsv}
        >
          {strings.statsExportCsv(lang)}
        </button>

        <button
          className="inline-btn danger"
          disabled={!daemonConnected && !stats}
          onClick={() => setConfirmClear((v) => !v)}
        >
          {strings.statsClearHistory(lang)}
        </button>
      </div>

      {/* Inline Clear Confirmation */}
      {confirmClear && (
        <div className="stats-confirm-banner">
          <span>
            {selectedAppKey
              ? strings.statsClearConfirmApp(selectedDisplayName, lang)
              : strings.statsClearConfirmAll(lang)}
          </span>
          <div style={{ display: "flex", gap: 6 }}>
            <button className="inline-btn" onClick={() => setConfirmClear(false)}>
              {strings.cancel(lang)}
            </button>
            <button className="inline-btn stats-danger-solid" onClick={handleConfirmClear}>
              {strings.confirmClear(lang)}
            </button>
          </div>
        </div>
      )}

      {/* Main Content */}
      {!daemonConnected && !stats ? (
        <div className="stats-daemon-required">
          <svg
            width="36"
            height="36"
            viewBox="0 0 24 24"
            fill="none"
            stroke="var(--amber-throttle)"
            strokeWidth="1.8"
            strokeLinecap="round"
            strokeLinejoin="round"
          >
            <line x1="18" y1="20" x2="18" y2="10" />
            <line x1="12" y1="20" x2="12" y2="4" />
            <line x1="6" y1="20" x2="6" y2="14" />
          </svg>
          <div className="stats-req-title">{strings.statsDaemonRequiredTitle(lang)}</div>
          <div className="stats-req-desc">{strings.statsDaemonRequiredDesc(lang)}</div>
          <button
            className="inline-btn primary"
            style={{ padding: "6px 16px", fontSize: 12.5 }}
            onClick={() => invoke("open_settings_window")}
          >
            {strings.statsOpenSettings(lang)}
          </button>
        </div>
      ) : (
        <div className="stats-content">
          {(selectedAppKey || exportNotice) && (
            <div className="stats-meta-row">
              {selectedAppKey && (
                <div className="stats-breadcrumb">
                  <button
                    className="stats-crumb-link"
                    onClick={() => {
                      setSelectedAppKey(null);
                      setHoveredIdx(null);
                      setConfirmClear(false);
                    }}
                  >
                    {strings.statsAllApps(lang)}
                  </button>
                  <span className="stats-crumb-sep">›</span>
                  <span className="stats-crumb-cur">{selectedDisplayName}</span>
                  <button
                    className="stats-crumb-clear"
                    title={strings.statsResetView(lang)}
                    onClick={() => {
                      setSelectedAppKey(null);
                      setHoveredIdx(null);
                      setConfirmClear(false);
                    }}
                  >
                    ×
                  </button>
                </div>
              )}
              <div style={{ flex: 1 }} />
              {exportNotice && (
                <div className={`stats-notice ${exportNotice.isError ? "error" : "ok"}`}>
                  {exportNotice.text}
                </div>
              )}
            </div>
          )}

          {error && <div className="stats-error-bar">{strings.statsLoadError(lang)}</div>}

          {/* KPI Cards */}
          <div className="stats-kpi-grid">
            <div className="stats-kpi-card">
              <div className="stats-kpi-label">
                <span className="dot" style={{ background: "var(--on-surface-variant)" }} />
                {strings.statsTotalTraffic(lang)}
              </div>
              <div className="stats-kpi-val mono">{formatBytesTotal(totalAll)}</div>
            </div>
            <div className="stats-kpi-card">
              <div className="stats-kpi-label">
                <span className="dot" style={{ background: "var(--electric-blue)" }} />
                {strings.download(lang)}
              </div>
              <div className="stats-kpi-val mono" style={{ color: "var(--electric-blue)" }}>
                ↓ {formatBytesTotal(totalRx)}
              </div>
            </div>
            <div className="stats-kpi-card">
              <div className="stats-kpi-label">
                <span className="dot" style={{ background: "var(--emerald-green)" }} />
                {strings.upload(lang)}
              </div>
              <div className="stats-kpi-val mono" style={{ color: "var(--emerald-green)" }}>
                ↑ {formatBytesTotal(totalTx)}
              </div>
            </div>
          </div>

          {/* Trend Chart Card */}
          <div className="stats-card">
            <div className="stats-card-head">
              <div className="stats-card-title">
                <span>{strings.statsTrendTitle(lang)}</span>
                {selectedAppKey && (
                  <span style={{ color: "var(--electric-blue)", fontWeight: 500 }}>
                    · {selectedDisplayName}
                  </span>
                )}
              </div>

              {hoveredBucket ? (
                <div className="stats-hover-readout mono">
                  <span>
                    {hoveredBucket.bucket_key.replace("T", " ")}
                    {stats?.granularity === "hour" ? ":00" : ""}
                  </span>
                  <span style={{ color: "var(--electric-blue)" }}>
                    ↓ {formatBytesTotal(hoveredBucket.rx_bytes)}
                  </span>
                  <span style={{ color: "var(--emerald-green)" }}>
                    ↑ {formatBytesTotal(hoveredBucket.tx_bytes)}
                  </span>
                  <span style={{ color: "var(--on-surface-variant)" }}>
                    {strings.statsSortTotal(lang)}:{" "}
                    {formatBytesTotal(hoveredBucket.rx_bytes + hoveredBucket.tx_bytes)}
                  </span>
                </div>
              ) : (
                <div className="stats-legend">
                  <span className="stats-legend-item">
                    <span
                      className="stats-legend-swatch"
                      style={{ background: "var(--electric-blue)" }}
                    />
                    {strings.download(lang)}
                  </span>
                  <span className="stats-legend-item">
                    <span
                      className="stats-legend-swatch"
                      style={{ background: "var(--emerald-green)" }}
                    />
                    {strings.upload(lang)}
                  </span>
                </div>
              )}
            </div>

            <StatsChart
              buckets={buckets}
              granularity={stats?.granularity ?? "hour"}
              hoveredIndex={hoveredIdx}
              onHoverChange={setHoveredIdx}
            />
          </div>

          {/* App Ranking Card */}
          <div className="stats-card stats-rank-card">
            <div className="stats-card-head">
              <div>
                <div className="stats-card-title">
                  {strings.statsAppsHeading(filteredApps.length, lang)}
                </div>
                {!selectedAppKey && filteredApps.length > 0 && (
                  <div className="stats-card-sub">{strings.statsDrillDownHint(lang)}</div>
                )}
              </div>

              <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
                <div className="segmented">
                  {SORTS.map((s) => (
                    <button
                      key={s}
                      className={`seg-btn ${sortBy === s ? "active" : ""}`}
                      onClick={() => setSortBy(s)}
                    >
                      {sortLabel(s)}
                    </button>
                  ))}
                </div>

                <div className="search-wrap" style={{ width: 155, flex: "none" }}>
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
                    placeholder={strings.statsSearchPlaceholder(lang)}
                    value={search}
                    onChange={(e) => setSearch(e.target.value)}
                  />
                </div>
              </div>
            </div>

            <div className="stats-table-head">
              <div className="stats-col-app">{strings.statsColApp(lang)}</div>
              <div className="stats-col-share">{strings.statsColShare(lang)}</div>
              <div className="stats-col-num">{strings.download(lang)}</div>
              <div className="stats-col-num">{strings.upload(lang)}</div>
              <div className="stats-col-num">{strings.statsSortTotal(lang)}</div>
            </div>

            <div className="stats-table-body">
              {filteredApps.length === 0 ? (
                <div className="stats-empty">
                  {search.trim()
                    ? strings.noMatchingApps(search.trim(), lang)
                    : strings.statsNoData(lang)}
                </div>
              ) : (
                filteredApps.map((app) => {
                  const total = app.rx_bytes + app.tx_bytes;
                  const share = Math.min(1, total / appsTotalAll);
                  const rxRatio = total > 0 ? app.rx_bytes / total : 0;
                  const isSel = selectedAppKey === app.app_key;
                  const iconUrl = app.bundle_path ? icons[app.bundle_path] : null;
                  return (
                    <button
                      key={app.app_key}
                      className={`stats-row ${isSel ? "selected" : ""}`}
                      onClick={() => {
                        setSelectedAppKey((cur) => (cur === app.app_key ? null : app.app_key));
                        setHoveredIdx(null);
                        setConfirmClear(false);
                      }}
                    >
                      <div className="stats-col-app stats-app-cell">
                        {iconUrl ? (
                          <img className="stats-app-icon" src={iconUrl} alt="" />
                        ) : (
                          <span className="stats-app-fallback">
                            {app.app_key === "system:other" ? "⋯" : ">_"}
                          </span>
                        )}
                        <span className="stats-app-name">{appDisplayName(app)}</span>
                      </div>
                      <div className="stats-col-share stats-share-cell">
                        <div className="stats-share-track">
                          <div
                            className="stats-share-rx"
                            style={{ width: `${share * rxRatio * 100}%` }}
                          />
                          <div
                            className="stats-share-tx"
                            style={{ width: `${share * (1 - rxRatio) * 100}%` }}
                          />
                        </div>
                        <span className="stats-share-pct mono">
                          {Math.round(share * 100)}%
                        </span>
                      </div>
                      <div
                        className="stats-col-num mono"
                        style={{ color: "var(--electric-blue)" }}
                      >
                        {formatBytesTotal(app.rx_bytes)}
                      </div>
                      <div
                        className="stats-col-num mono"
                        style={{ color: "var(--emerald-green)" }}
                      >
                        {formatBytesTotal(app.tx_bytes)}
                      </div>
                      <div className="stats-col-num mono" style={{ fontWeight: 600 }}>
                        {formatBytesTotal(total)}
                      </div>
                    </button>
                  );
                })
              )}
            </div>
          </div>
        </div>
      )}
    </div>
  );
};
