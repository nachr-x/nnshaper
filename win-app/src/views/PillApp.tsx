import React, { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { InitialState, SnapshotPayload, UiSettings } from "../types";
import { formatCompactPillParts } from "../format";
import { resolveLanguage } from "../i18n";

const DownArrow: React.FC = () => (
  <svg
    className="pill-arrow"
    viewBox="0 0 10 10"
    fill="none"
    stroke="currentColor"
    strokeWidth="1.7"
    strokeLinecap="round"
    strokeLinejoin="round"
    aria-hidden="true"
  >
    <path d="M5 1.5v7" />
    <path d="M2.25 5.75 5 8.5l2.75-2.75" />
  </svg>
);

const UpArrow: React.FC = () => (
  <svg
    className="pill-arrow"
    viewBox="0 0 10 10"
    fill="none"
    stroke="currentColor"
    strokeWidth="1.7"
    strokeLinecap="round"
    strokeLinejoin="round"
    aria-hidden="true"
  >
    <path d="M5 8.5v-7" />
    <path d="M2.25 4.25 5 1.5l2.75 2.75" />
  </svg>
);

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
    pill_muted: false,
    hide_pill_in_fullscreen: true,
    pill_x: null,
    pill_y: null,
    launch_at_login: false,
  });
  const downPos = useRef<{ x: number; y: number } | null>(null);
  const dragging = useRef(false);
  const dragInFlight = useRef(false);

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
  const down = formatCompactPillParts(
    payload.snapshot.global_rx_bps,
    settings.speed_unit,
    settings.noise_threshold
  );
  const up = formatCompactPillParts(
    payload.snapshot.global_tx_bps,
    settings.speed_unit,
    settings.noise_threshold
  );

  const handlePointerDown = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    downPos.current = { x: e.screenX, y: e.screenY };
    dragging.current = false;
    dragInFlight.current = false;
    invoke("begin_pill_drag");
  };

  const handlePointerMove = (e: React.PointerEvent<HTMLDivElement>) => {
    if (!downPos.current) return;
    if (!dragging.current) {
      const dx = Math.abs(e.screenX - downPos.current.x);
      const dy = Math.abs(e.screenY - downPos.current.y);
      if (dx <= 4 && dy <= 4) return;
      dragging.current = true;
    }
    if (!dragInFlight.current) {
      dragInFlight.current = true;
      invoke("move_pill_drag").finally(() => {
        dragInFlight.current = false;
      });
    }
  };

  const handlePointerUp = (e: React.PointerEvent<HTMLDivElement>) => {
    if (e.button !== 0) return;
    if (e.currentTarget.hasPointerCapture(e.pointerId)) {
      e.currentTarget.releasePointerCapture(e.pointerId);
    }
    if (dragging.current) {
      downPos.current = null;
      dragging.current = false;
      invoke("end_pill_drag");
    } else if (downPos.current) {
      downPos.current = null;
      dragging.current = false;
      invoke("toggle_popover_near_pill");
    }
  };

  const handleLostPointerCapture = () => {
    if (dragging.current) {
      downPos.current = null;
      dragging.current = false;
      invoke("end_pill_drag");
    } else {
      downPos.current = null;
    }
  };

  return (
    <div
      className={`pill-root ${settings.pill_muted ? "muted" : ""}`}
      onPointerDown={handlePointerDown}
      onPointerMove={handlePointerMove}
      onPointerUp={handlePointerUp}
      onLostPointerCapture={handleLostPointerCapture}
      onContextMenu={(e) => {
        e.preventDefault();
        invoke("show_pill_context_menu", { lang });
      }}
      title={`nnShaper · ↑ ${up.value} ${up.unit} / ↓ ${down.value} ${down.unit}`}
    >
      <div className="pill-rows">
        <div className={`pill-metric ${up.active ? "up-active" : "idle"}`}>
          <UpArrow />
          <span className="pill-val mono">{up.value}</span>
          <span className="pill-unit mono">{up.unit}</span>
        </div>
        <div className={`pill-metric ${down.active ? "down-active" : "idle"}`}>
          <DownArrow />
          <span className="pill-val mono">{down.value}</span>
          <span className="pill-unit mono">{down.unit}</span>
        </div>
      </div>
    </div>
  );
};
