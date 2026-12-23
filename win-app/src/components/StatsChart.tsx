import React, { useEffect, useMemo, useRef, useState } from "react";
import { TrafficBucket } from "../types";
import { formatBytesTotal } from "../format";

interface Props {
  buckets: TrafficBucket[];
  granularity: string;
  hoveredIndex: number | null;
  onHoverChange: (index: number | null) => void;
}

export const StatsChart: React.FC<Props> = ({
  buckets,
  granularity: _granularity,
  hoveredIndex,
  onHoverChange,
}) => {
  const wrapRef = useRef<HTMLDivElement | null>(null);
  const [svgWidth, setSvgWidth] = useState(680);

  useEffect(() => {
    const el = wrapRef.current;
    if (!el) return;
    const update = () => {
      const w = Math.floor(el.getBoundingClientRect().width);
      if (w > 0) setSvgWidth(w);
    };
    update();
    const ro = new ResizeObserver(update);
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const svgHeight = 160;
  const padLeft = 58;
  const padRight = 8;
  const padTop = 10;
  const padBottom = 22;
  const plotW = Math.max(1, svgWidth - padLeft - padRight);
  const plotH = Math.max(1, svgHeight - padTop - padBottom);

  const maxVal = useMemo(() => {
    const m = buckets.reduce((acc, b) => Math.max(acc, b.rx_bytes + b.tx_bytes), 0);
    return Math.max(m, 1024);
  }, [buckets]);

  const count = buckets.length;
  const slotW = count > 0 ? plotW / count : plotW;
  const gap = Math.min(4, slotW * 0.25);
  const barW = Math.max(2, slotW - gap);
  const labelStep = count <= 10 ? 1 : count <= 24 ? 3 : 5;

  const yTicks = [0, 0.5, 1];

  return (
    <div ref={wrapRef} className="stats-chart-wrap" onMouseLeave={() => onHoverChange(null)}>
      <svg
        className="stats-chart-svg"
        width={svgWidth}
        height={svgHeight}
        viewBox={`0 0 ${svgWidth} ${svgHeight}`}
      >
        {/* Horizontal Gridlines */}
        {yTicks.map((frac) => {
          const y = padTop + plotH * (1 - frac);
          return (
            <g key={frac}>
              <line
                x1={padLeft}
                y1={y}
                x2={svgWidth - padRight}
                y2={y}
                stroke="var(--outline-variant)"
                strokeOpacity={frac === 0 ? 0.8 : 0.45}
                strokeWidth="1"
                strokeDasharray={frac === 0 ? undefined : "3 3"}
              />
              <text
                x={padLeft - 6}
                y={y + 3}
                textAnchor="end"
                className="stats-axis-label mono"
              >
                {formatBytesTotal(maxVal * frac)}
              </text>
            </g>
          );
        })}

        {/* Bars */}
        {buckets.map((b, idx) => {
          const xSlot = padLeft + slotW * idx;
          const xCenter = xSlot + slotW / 2;
          const xBar = xCenter - barW / 2;
          const rxH = (b.rx_bytes / maxVal) * plotH;
          const txH = (b.tx_bytes / maxVal) * plotH;
          const isHovered = hoveredIndex === idx;
          const dimmed = hoveredIndex !== null && !isHovered;
          const opacity = dimmed ? 0.42 : 0.92;
          const rxRadius = txH > 0 ? 0 : Math.min(3, barW / 2);
          const txRadius = Math.min(3, barW / 2);

          return (
            <g
              key={b.bucket_key}
              className="stats-bar-slot"
              onMouseEnter={() => onHoverChange(idx)}
            >
              {/* Invisible hover target covering full column height */}
              <rect
                x={xSlot}
                y={padTop}
                width={slotW}
                height={plotH}
                fill={isHovered ? "var(--on-surface)" : "transparent"}
                fillOpacity={isHovered ? 0.06 : 0}
              />
              {rxH > 0 && (
                <rect
                  x={xBar}
                  y={padTop + plotH - rxH}
                  width={barW}
                  height={rxH}
                  rx={rxRadius}
                  fill="var(--electric-blue)"
                  fillOpacity={opacity}
                />
              )}
              {txH > 0 && (
                <rect
                  x={xBar}
                  y={padTop + plotH - rxH - txH}
                  width={barW}
                  height={txH}
                  rx={txRadius}
                  fill="var(--emerald-green)"
                  fillOpacity={opacity}
                />
              )}
              {(idx % labelStep === 0 || idx === count - 1) && (
                <text
                  x={xCenter}
                  y={svgHeight - 6}
                  textAnchor="middle"
                  className={`stats-axis-label mono ${isHovered ? "active" : ""}`}
                >
                  {b.label}
                </text>
              )}
            </g>
          );
        })}
      </svg>
    </div>
  );
};
