import React from "react";
import { ResolvedLanguage, SpeedPoint } from "../types";
import { strings } from "../i18n";

interface SparklineProps {
  history: SpeedPoint[];
  lang: ResolvedLanguage;
}

export const Sparkline: React.FC<SparklineProps> = ({ history, lang }) => {
  const width = 332;
  const height = 48;
  const pts = history.length > 0 ? history : [{ rx_bps: 0, tx_bps: 0 }];
  const maxVal = Math.max(
    10_240,
    ...pts.map((p) => Math.max(p.rx_bps, p.tx_bps))
  );

  const buildPath = (getter: (p: SpeedPoint) => number) => {
    const step = pts.length > 1 ? width / (pts.length - 1) : width;
    return pts
      .map((p, i) => {
        const x = i * step;
        const y = height - 2 - (getter(p) / maxVal) * (height - 6);
        return `${i === 0 ? "M" : "L"}${x.toFixed(1)},${y.toFixed(1)}`;
      })
      .join(" ");
  };

  const rxLine = buildPath((p) => p.rx_bps);
  const txLine = buildPath((p) => p.tx_bps);
  const rxArea = `${rxLine} L${width},${height} L0,${height} Z`;
  const txArea = `${txLine} L${width},${height} L0,${height} Z`;

  return (
    <div>
      <svg
        width="100%"
        height={height}
        viewBox={`0 0 ${width} ${height}`}
        preserveAspectRatio="none"
        style={{
          display: "block",
          background: "var(--surface-lowest)",
          borderRadius: 6,
          border: "1px solid var(--outline-variant)",
        }}
      >
        <defs>
          <linearGradient id="nnRxGrad" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="var(--electric-blue)" stopOpacity="0.32" />
            <stop offset="100%" stopColor="var(--electric-blue)" stopOpacity="0.02" />
          </linearGradient>
          <linearGradient id="nnTxGrad" x1="0" y1="0" x2="0" y2="1">
            <stop offset="0%" stopColor="var(--emerald-green)" stopOpacity="0.24" />
            <stop offset="100%" stopColor="var(--emerald-green)" stopOpacity="0.02" />
          </linearGradient>
        </defs>
        <line
          x1="0"
          y1={height * 0.33}
          x2={width}
          y2={height * 0.33}
          stroke="var(--outline-variant)"
          strokeDasharray="2 3"
          strokeWidth="0.75"
        />
        <line
          x1="0"
          y1={height * 0.66}
          x2={width}
          y2={height * 0.66}
          stroke="var(--outline-variant)"
          strokeDasharray="2 3"
          strokeWidth="0.75"
        />
        <path d={rxArea} fill="url(#nnRxGrad)" />
        <path
          d={rxLine}
          fill="none"
          stroke="var(--electric-blue)"
          strokeWidth="1.6"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
        <path d={txArea} fill="url(#nnTxGrad)" />
        <path
          d={txLine}
          fill="none"
          stroke="var(--emerald-green)"
          strokeWidth="1.4"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
      </svg>
      <div
        className="mono"
        style={{
          display: "flex",
          justifyContent: "space-between",
          fontSize: 10,
          color: "var(--outline)",
          marginTop: 4,
        }}
      >
        <span>{strings.minus60s(lang)}</span>
        <span>{strings.minus30s(lang)}</span>
        <span>{strings.now(lang)}</span>
      </div>
    </div>
  );
};
