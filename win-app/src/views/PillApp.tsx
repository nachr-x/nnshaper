import React, { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { InitialState, SnapshotPayload, UiSettings } from "../types";
import { formatCompactPillRate } from "../format";
import { resolveLanguage, strings } from "../i18n";

export const PillApp: React.FC = () => {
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
      history: [],
      apps: [],
    },
  });
  const [settings, setSettings] = useState<UiSettings>({
    language: "system",
    speed_unit: "MB/s",
    noise_threshold: 1024,
    show_pill: true,
    pill_x: null,
    pill_y: null,
    launch_at_login: false,
  });
  const [ctxOpen, setCtxOpen] = useState(false);
  const downPos = useRef<{ x: number; y: number } | null>(null);
  const dragging = useRef(false);

  useEffect(() => {
    invoke<InitialState>("get_initial_state").then((init) => {
      setPayload(init.payload);
      setSettings(init.settings);
    });
    const un1 = listen<SnapshotPayload>("nnshaper:snapshot", (e) => setPayload(e.payload));
    const un2 = listen<UiSettings>("nnshaper:settings", (e) => setSettings(e.payload));
    return () => {
      un1.then((f) => f());
      un2.then((f) => f());
    };
  }, []);

  const lang = resolveLanguage(settings.language);
  const up = formatCompactPillRate(
    payload.snapshot.global_tx_bps,
    settings.speed_unit,
    settings.noise_threshold
  );
  const down = formatCompactPillRate(
    payload.snapshot.global_rx_bps,
    settings.speed_unit,
    settings.noise_threshold
  );

  const handleMouseDown = (e: React.MouseEvent) => {
    if (e.button !== 0 || ctxOpen) return;
    downPos.current = { x: e.screenX, y: e.screenY };
    dragging.current = false;
  };

  const handleMouseMove = async (e: React.MouseEvent) => {
    if (!downPos.current || dragging.current) return;
    const dx = Math.abs(e.screenX - downPos.current.x);
    const dy = Math.abs(e.screenY - downPos.current.y);
    if (dx > 4 || dy > 4) {
      dragging.current = true;
      downPos.current = null;
      await getCurrentWindow().startDragging();
    }
  };

  const handleMouseUp = (e: React.MouseEvent) => {
    if (e.button !== 0 || ctxOpen) return;
    if (downPos.current && !dragging.current) {
      invoke("toggle_popover_near_pill");
    }
    downPos.current = null;
    dragging.current = false;
  };

  if (ctxOpen) {
    return (
      <div
        className="pill-ctx-menu"
        onMouseLeave={() => setCtxOpen(false)}
      >
        <button
          className="inline-btn"
          style={{ padding: "3px 6px", fontSize: 10 }}
          onClick={() => {
            setCtxOpen(false);
            invoke("toggle_popover_near_pill");
          }}
        >
          {lang === "zh-Hans" ? "面板" : "Panel"}
        </button>
        <button
          className="inline-btn"
          style={{ padding: "3px 6px", fontSize: 10 }}
          onClick={() => {
            setCtxOpen(false);
            invoke("open_settings_window");
          }}
        >
          {lang === "zh-Hans" ? "设置" : "Set"}
        </button>
        <button
          className="inline-btn danger"
          style={{ padding: "3px 6px", fontSize: 10 }}
          title={strings.hidePill(lang)}
          onClick={() => {
            setCtxOpen(false);
            invoke("hide_pill");
          }}
        >
          ×
        </button>
      </div>
    );
  }

  return (
    <div
      className="pill-root mono"
      onMouseDown={handleMouseDown}
      onMouseMove={handleMouseMove}
      onMouseUp={handleMouseUp}
      onContextMenu={(e) => {
        e.preventDefault();
        setCtxOpen(true);
      }}
      title={`nnShaper · ↑ ${up} / ↓ ${down}`}
    >
      <div className="pill-line" style={{ color: "var(--menu-upload)" }}>
        <span style={{ fontSize: 10 }}>↑</span>
        <span>{up}</span>
      </div>
      <div className="pill-line" style={{ color: "var(--menu-download)" }}>
        <span style={{ fontSize: 10 }}>↓</span>
        <span>{down}</span>
      </div>
    </div>
  );
};
