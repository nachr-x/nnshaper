import React, { useEffect, useState } from "react";
import { invoke } from "@tauri-apps/api/core";
import { AppTrafficEntry, LimitDirection, ResolvedLanguage, SpeedUnit } from "../types";
import {
  bpsFromSlider,
  formatDisplayRate,
  formatLimitBadgeRate,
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
  noiseThreshold: number;
  isExpanded: boolean;
  isStagedPreset: boolean;
  shaperAvailable: boolean;
  onHoverChange: (hovered: boolean) => void;
  onToggleExpand: () => void;
  onApplyRule: (dlBps: number | null, ulBps: number | null, blocked: boolean) => void;
}

export const AppRow: React.FC<AppRowProps> = ({
  app,
  lang,
  speedUnit,
  noiseThreshold,
  isExpanded,
  isStagedPreset,
  shaperAvailable,
  onHoverChange,
  onToggleExpand,
  onApplyRule,
}) => {
  const [iconUrl, setIconUrl] = useState<string | null>(() => {
    const p = app.bundle_path || app.app_id;
    return iconCache.get(p) ?? null;
  });
  const [draftDl, setDraftDl] = useState<number>(
    sliderFromBps(app.rule?.download_limit_bps, speedUnit)
  );
  const [draftUl, setDraftUl] = useState<number>(
    sliderFromBps(app.rule?.upload_limit_bps, speedUnit)
  );
  const [editingDir, setEditingDir] = useState<LimitDirection | null>(null);
  const [customText, setCustomText] = useState("");
  const [customError, setCustomError] = useState(false);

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
    setDraftDl(sliderFromBps(app.rule?.download_limit_bps, speedUnit));
    setDraftUl(sliderFromBps(app.rule?.upload_limit_bps, speedUnit));
  }, [app.rule?.download_limit_bps, app.rule?.upload_limit_bps, speedUnit, isExpanded]);

  const isBlocked = app.rule?.blocked ?? false;
  const dlLimit = app.rule?.download_limit_bps ?? null;
  const ulLimit = app.rule?.upload_limit_bps ?? null;

  const limitBadge = (() => {
    const parts: string[] = [];
    if (dlLimit != null) parts.push(`↓${formatLimitBadgeRate(dlLimit, speedUnit)}`);
    if (ulLimit != null) parts.push(`↑${formatLimitBadgeRate(ulLimit, speedUnit)}`);
    return parts.length > 0 ? parts.join(" ") : null;
  })();

  const renderLimitSection = (dir: LimitDirection) => {
    const isDl = dir === "download";
    const sliderVal = isDl ? draftDl : draftUl;
    const setSliderVal = isDl ? setDraftDl : setDraftUl;
    const previewBps = bpsFromSlider(sliderVal, speedUnit);
    const savedBps = isDl ? dlLimit : ulLimit;
    const otherBps = isDl ? ulLimit : dlLimit;
    const isDirty = previewBps !== savedBps;
    const isEditing = editingDir === dir;

    const commit = (newBps: number | null) => {
      if (isDl) {
        onApplyRule(newBps, otherBps, isBlocked);
      } else {
        onApplyRule(otherBps, newBps, isBlocked);
      }
    };

    const submitCustom = () => {
      const parsed = parseCustomRateInput(customText, speedUnit);
      if (parsed === undefined) {
        setCustomError(true);
        return;
      }
      setCustomError(false);
      setEditingDir(null);
      setSliderVal(sliderFromBps(parsed, speedUnit));
      commit(parsed);
    };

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
                    borderColor: customError ? "var(--coral-red)" : "var(--electric-blue)",
                  }}
                  autoFocus
                  value={customText}
                  onChange={(e) => {
                    setCustomText(e.target.value);
                    setCustomError(false);
                  }}
                  onKeyDown={(e) => {
                    if (e.key === "Enter") submitCustom();
                    if (e.key === "Escape") setEditingDir(null);
                  }}
                  placeholder={speedUnit === "MB/s" ? "e.g. 2MB" : "e.g. 10Mbps"}
                />
                <button className="inline-btn primary" style={{ padding: "2px 6px" }} onClick={submitCustom}>
                  OK
                </button>
              </div>
            ) : (
              <button
                className="rate-chip-btn mono"
                onClick={() => {
                  setEditingDir(dir);
                  setCustomError(false);
                  setCustomText(
                    previewBps != null ? formatLimitBadgeRate(previewBps, speedUnit) : ""
                  );
                }}
              >
                {previewBps != null
                  ? formatLimitBadgeRate(previewBps, speedUnit)
                  : strings.unlimited(lang)}
              </button>
            )}
            {isDirty && !isEditing && (
              <button
                className="inline-btn primary"
                style={{ padding: "2px 7px", fontSize: 10.5 }}
                disabled={!shaperAvailable}
                onClick={() => commit(previewBps)}
              >
                {strings.apply(lang)}
              </button>
            )}
          </div>
        </div>
        <input
          type="range"
          min={0}
          max={1}
          step={0.01}
          value={sliderVal}
          disabled={!shaperAvailable}
          className="rate-range"
          style={{ accentColor: isDl ? "var(--electric-blue)" : "var(--emerald-green)" }}
          onChange={(e) => setSliderVal(parseFloat(e.target.value))}
          onMouseUp={() => commit(bpsFromSlider(sliderVal, speedUnit))}
          onKeyUp={() => commit(bpsFromSlider(sliderVal, speedUnit))}
        />
        <div className="preset-row">
          {presetOptions(speedUnit).map((opt) => (
            <button
              key={opt.label}
              className={`preset-btn mono ${savedBps === opt.bps ? "active" : ""}`}
              disabled={!shaperAvailable}
              onClick={() => {
                setSliderVal(sliderFromBps(opt.bps, speedUnit));
                commit(opt.bps);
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
              : isBlocked
              ? formatDisplayRate(0, speedUnit, noiseThreshold)
              : `↓ ${formatDisplayRate(app.rx_bps, speedUnit, noiseThreshold)} · ↑ ${formatDisplayRate(
                  app.tx_bps,
                  speedUnit,
                  noiseThreshold
                )}`}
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
          <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
            <div>
              <div style={{ fontSize: 11.5, fontWeight: 600 }}>
                {strings.blockNetwork(lang)}
              </div>
              <div style={{ fontSize: 10.5, color: "var(--on-surface-variant)" }}>
                {strings.blockNetworkDesc(lang)}
              </div>
            </div>
            <label className="switch danger">
              <input
                type="checkbox"
                checked={isBlocked}
                disabled={!shaperAvailable}
                onChange={(e) => onApplyRule(dlLimit, ulLimit, e.target.checked)}
              />
              <span className="slider-track" />
            </label>
          </div>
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
