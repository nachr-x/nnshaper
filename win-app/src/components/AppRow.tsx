import React, { useEffect, useRef, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { AppTrafficEntry, LimitDirection, ResolvedLanguage, SpeedUnit } from "../types";
import {
  bpsFromSlider,
  formatLimitBadgeRate,
  formatRate,
  getBlockProtection,
  parseCustomRateInput,
  presetOptions,
  sliderFromBps,
} from "../format";
import { strings } from "../i18n";

const iconCache = new Map<string, string | null>();

interface AppRowProps {
  app: AppTrafficEntry;
  lang: ResolvedLanguage;
  speedUnit: SpeedUnit;
  isExpanded: boolean;
  isStagedPreset: boolean;
  shaperAvailable: boolean;
  confirmingBlock: boolean;
  onConfirmingBlockChange: (confirming: boolean) => void;
  onHoverChange: (hovered: boolean) => void;
  onToggleExpand: () => void;
  onApplyRule: (dlBps: number | null, ulBps: number | null, blocked: boolean) => Promise<void> | void;
}

export const AppRow: React.FC<AppRowProps> = ({
  app,
  lang,
  speedUnit,
  isExpanded,
  isStagedPreset,
  shaperAvailable,
  confirmingBlock,
  onConfirmingBlockChange,
  onHoverChange,
  onToggleExpand,
  onApplyRule,
}) => {
  const [iconUrl, setIconUrl] = useState<string | null>(() => {
    const p = app.bundle_path || app.app_id;
    return iconCache.get(p) ?? null;
  });
  const [draftDl, setDraftDl] = useState<number | null>(null);
  const [draftUl, setDraftUl] = useState<number | null>(null);
  const sliderDirtyRef = useRef<{ download: boolean; upload: boolean }>({
    download: false,
    upload: false,
  });
  const [editingDir, setEditingDir] = useState<LimitDirection | null>(null);
  const [customText, setCustomText] = useState("");
  const [customError, setCustomError] = useState<
    null | { kind: "invalid" } | { kind: "exceedsMax"; maxLabel: string }
  >(null);

  useEffect(() => {
    const path = app.bundle_path || app.app_id;
    if (!path || path.startsWith("pid:")) return;
    if (iconCache.has(path)) {
      setIconUrl(iconCache.get(path) ?? null);
      return;
    }
    let cancelled = false;
    invoke<string | null>("get_app_icon", { path })
      .then((res) => {
        iconCache.set(path, res ?? null);
        if (!cancelled) setIconUrl(res ?? null);
      })
      .catch(() => {
        iconCache.set(path, null);
      });
    return () => {
      cancelled = true;
    };
  }, [app.bundle_path, app.app_id]);

  useEffect(() => {
    setDraftDl(null);
    setDraftUl(null);
    sliderDirtyRef.current.download = false;
    sliderDirtyRef.current.upload = false;
  }, [app.app_id, speedUnit, isExpanded]);

  const isBlocked = app.rule?.blocked ?? false;
  const protection = getBlockProtection(app.app_id);
  const dlLimit = app.rule?.download_limit_bps ?? null;
  const ulLimit = app.rule?.upload_limit_bps ?? null;

  const limitBadge = (() => {
    const parts: string[] = [];
    if (dlLimit != null) parts.push(`↓ ${formatLimitBadgeRate(dlLimit, speedUnit)}`);
    if (ulLimit != null) parts.push(`↑ ${formatLimitBadgeRate(ulLimit, speedUnit)}`);
    return parts.length > 0 ? parts.join(" · ") : null;
  })();

  const renderLimitSection = (dir: LimitDirection) => {
    const isDl = dir === "download";
    const draftVal = isDl ? draftDl : draftUl;
    const setDraftVal = isDl ? setDraftDl : setDraftUl;
    const savedBps = isDl ? dlLimit : ulLimit;
    const otherBps = isDl ? ulLimit : dlLimit;
    const sliderVal = draftVal ?? sliderFromBps(savedBps, speedUnit);
    const displayBps = draftVal !== null ? bpsFromSlider(draftVal, speedUnit) : savedBps;
    const isEditing = editingDir === dir;

    const commit = async (newBps: number | null) => {
      try {
        if (isDl) {
          await onApplyRule(newBps, otherBps, false);
        } else {
          await onApplyRule(otherBps, newBps, false);
        }
      } finally {
        setDraftVal(null);
      }
    };

    const submitCustom = () => {
      const res = parseCustomRateInput(customText, speedUnit);
      if (res.kind === "invalid") {
        setCustomError({ kind: "invalid" });
        return;
      }
      if (res.kind === "exceedsMax") {
        setCustomError({ kind: "exceedsMax", maxLabel: res.maxLabel });
        return;
      }
      setCustomError(null);
      setEditingDir(null);
      sliderDirtyRef.current[dir] = false;
      setDraftVal(null);
      void commit(res.kind === "valid" ? res.bps : null);
    };

    const inputBorderColor =
      customError?.kind === "invalid"
        ? "var(--coral-red)"
        : customError?.kind === "exceedsMax"
        ? "var(--amber-throttle)"
        : "var(--electric-blue)";

    const chipClass =
      displayBps != null ? "throttled" : isDl ? "unlimited-dl" : "unlimited-ul";

    return (
      <div>
        <div className="limit-header">
          <span style={{ color: "var(--on-surface-variant)", fontWeight: 500 }}>
            {isDl ? strings.downloadLimit(lang) : strings.uploadLimit(lang)}
          </span>
          <div style={{ display: "flex", alignItems: "center", gap: 6 }}>
            {isEditing ? (
              <div style={{ display: "flex", alignItems: "center", gap: 4 }}>
                <input
                  className="search-box mono"
                  style={{
                    width: 84,
                    height: 22,
                    borderColor: inputBorderColor,
                  }}
                  autoFocus
                  value={customText}
                  onChange={(e) => {
                    setCustomText(e.target.value);
                    setCustomError(null);
                  }}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") submitCustom();
                    if (e.key === "Escape") {
                      setCustomError(null);
                      setEditingDir(null);
                    }
                  }}
                  placeholder={speedUnit === "MB/s" ? "e.g. 2MB" : "e.g. 10Mbps"}
                />
                <button className="inline-btn primary" style={{ padding: "2px 6px" }} onClick={submitCustom}>
                  OK
                </button>
              </div>
            ) : (
              <button
                className={`rate-chip-btn mono ${chipClass}`}
                onClick={() => {
                  setEditingDir(dir);
                  setCustomError(null);
                  setCustomText(
                    displayBps != null ? formatLimitBadgeRate(displayBps, speedUnit) : ""
                  );
                }}
              >
                {displayBps != null
                  ? formatLimitBadgeRate(displayBps, speedUnit)
                  : strings.unlimited(lang)}
              </button>
            )}
          </div>
        </div>
        {isEditing && customError?.kind === "exceedsMax" && (
          <div className="limit-warning">
            <span>⚠</span>
            <span>{strings.maxLimitWarning(customError.maxLabel, lang)}</span>
          </div>
        )}
        <input
          type="range"
          min={0}
          max={1}
          step={0.01}
          value={sliderVal}
          disabled={!shaperAvailable}
          className="rate-range"
          style={{ accentColor: isDl ? "var(--electric-blue)" : "var(--emerald-green)" }}
          onChange={(e) => {
            sliderDirtyRef.current[dir] = true;
            setDraftVal(parseFloat(e.target.value));
          }}
          onPointerUp={(e) => {
            if (!sliderDirtyRef.current[dir]) return;
            sliderDirtyRef.current[dir] = false;
            void commit(bpsFromSlider(parseFloat(e.currentTarget.value), speedUnit));
          }}
          onKeyUp={(e) => {
            if (!sliderDirtyRef.current[dir]) return;
            sliderDirtyRef.current[dir] = false;
            void commit(bpsFromSlider(parseFloat(e.currentTarget.value), speedUnit));
          }}
        />
        <div className="preset-row">
          {presetOptions(speedUnit).map((opt) => (
            <button
              key={opt.label}
              className={`preset-btn mono ${!isBlocked && savedBps === opt.bps ? "active" : ""}`}
              disabled={!shaperAvailable}
              onClick={() => {
                sliderDirtyRef.current[dir] = false;
                setDraftVal(null);
                void commit(opt.bps);
              }}
            >
              {opt.label}
            </button>
          ))}
        </div>
      </div>
    );
  };

  return (
    <div
      className={`app-row ${isExpanded ? "expanded" : ""}`}
      onMouseEnter={() => onHoverChange(true)}
      onMouseLeave={() => onHoverChange(false)}
      style={{ opacity: isBlocked && !isExpanded ? 0.72 : 1 }}
    >
      <div className="app-row-header" onClick={onToggleExpand}>
        {iconUrl ? (
          <img src={iconUrl} alt="" className="app-icon" />
        ) : (
          <div className="app-icon-fallback">{(app.name || "?").slice(0, 1).toUpperCase()}</div>
        )}

        <div className="app-meta">
          <div className="app-name-line">
            <span className="app-name" title={app.app_id}>
              {app.name}
            </span>
            {isBlocked ? (
              <span className="badge badge-blocked">{strings.badgeBlocked(lang)}</span>
            ) : isStagedPreset ? (
              <span className="badge badge-preset">{strings.badgePreset(lang)}</span>
            ) : limitBadge ? (
              <span className="badge badge-throttled mono">{limitBadge}</span>
            ) : null}
          </div>
          <div className="app-speed mono">
            {isStagedPreset
              ? strings.presetHint(lang)
              : `↓ ${formatRate(app.rx_bps, speedUnit)} · ↑ ${formatRate(app.tx_bps, speedUnit)}`}
          </div>
        </div>

        <svg
          width="14"
          height="14"
          viewBox="0 0 24 24"
          fill="none"
          stroke="currentColor"
          strokeWidth="2.2"
          strokeLinecap="round"
          strokeLinejoin="round"
          style={{
            color: "var(--on-surface-variant)",
            transform: isExpanded ? "rotate(180deg)" : "none",
            transition: "transform 0.15s",
            flexShrink: 0,
          }}
        >
          <polyline points="6 9 12 15 18 9" />
        </svg>
      </div>

      {isExpanded && (
        <div className="app-expand-body">
          {renderLimitSection("download")}
          {renderLimitSection("upload")}
          <div className="divider" />
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between", gap: 8 }}>
            <div>
              <div style={{ fontSize: 11.5, fontWeight: 600 }}>
                {strings.blockNetwork(lang)}
              </div>
              <div style={{ fontSize: 10.5, color: "var(--on-surface-variant)" }}>
                {protection === "self"
                  ? strings.blockSelfDisabled(lang)
                  : strings.blockNetworkDesc(lang)}
              </div>
            </div>
            <label className="switch danger">
              <input
                type="checkbox"
                checked={isBlocked}
                disabled={!shaperAvailable || protection === "self"}
                onChange={(e) => {
                  const wantBlock = e.target.checked;
                  if (wantBlock && protection === "critical" && !isBlocked) {
                    onConfirmingBlockChange(true);
                    return;
                  }
                  onConfirmingBlockChange(false);
                  void onApplyRule(dlLimit, ulLimit, wantBlock);
                }}
              />
              <span className="slider-track" />
            </label>
          </div>
          {confirmingBlock && !isBlocked && (
            <div className="critical-block-warn">
              <div className="critical-block-warn-text">
                <span>⚠</span>
                <span>{strings.criticalBlockWarn(app.name, lang)}</span>
              </div>
              <div className="critical-block-warn-actions">
                <button
                  className="inline-btn"
                  onClick={() => onConfirmingBlockChange(false)}
                >
                  {strings.cancel(lang)}
                </button>
                <button
                  className="inline-btn danger"
                  onClick={() => {
                    onConfirmingBlockChange(false);
                    void onApplyRule(dlLimit, ulLimit, true);
                  }}
                >
                  {strings.blockAnyway(lang)}
                </button>
              </div>
            </div>
          )}
          {(app.rule != null || isStagedPreset) && (
            <div style={{ display: "flex", justifyContent: "flex-end" }}>
              <button
                className="inline-btn danger"
                onClick={() => onApplyRule(null, null, false)}
              >
                {strings.clearRule(lang)}
              </button>
            </div>
          )}
        </div>
      )}
    </div>
  );
};
