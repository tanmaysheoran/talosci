import React, { useMemo, useState } from "react";
import type { TraceDiffPoint } from "../types";

interface LapChartsProps {
  circuitName: string;
  trace: TraceDiffPoint[];
}

export const LapCharts: React.FC<LapChartsProps> = ({ circuitName, trace }) => {
  const [hoverIdx, setHoverIdx] = useState<number | null>(null);

  const stats = useMemo(() => {
    if (trace.length < 2) return null;
    const maxDist = Math.max(trace[trace.length - 1].distance_m, 1);
    let minSpd = Infinity;
    let maxSpd = 0;
    let maxAbsDt = 0.02;
    let minX = Infinity;
    let maxX = -Infinity;
    let minY = Infinity;
    let maxY = -Infinity;
    let maxG = 1.5;

    for (const pt of trace) {
      minSpd = Math.min(minSpd, pt.base_speed_kmh, pt.head_speed_kmh);
      maxSpd = Math.max(maxSpd, pt.base_speed_kmh, pt.head_speed_kmh);
      maxAbsDt = Math.max(maxAbsDt, Math.abs(pt.delta_time_s));
      minX = Math.min(minX, pt.x_m);
      maxX = Math.max(maxX, pt.x_m);
      minY = Math.min(minY, pt.y_m);
      maxY = Math.max(maxY, pt.y_m);
      maxG = Math.max(
        maxG,
        Math.abs(pt.base_ax_g),
        Math.abs(pt.base_ay_g),
        Math.abs(pt.head_ax_g),
        Math.abs(pt.head_ay_g)
      );
    }

    return {
      maxDist,
      minSpd: Math.max(0, Math.floor((minSpd - 10) / 10) * 10),
      maxSpd: Math.ceil((maxSpd + 10) / 10) * 10,
      maxAbsDt: maxAbsDt * 1.15,
      minX,
      maxX,
      minY,
      maxY,
      maxG: Math.ceil(maxG * 1.1),
    };
  }, [trace]);

  if (!stats || trace.length < 2) {
    return (
      <div className="chart-panel" style={{ color: "#94a3b8" }}>
        No telemetry trace available for {circuitName}.
      </div>
    );
  }

  const activePt = hoverIdx !== null && trace[hoverIdx] ? trace[hoverIdx] : trace[trace.length - 1];

  // ---- 1. Real-GPS 2D Circuit Map ----
  const mapW = 280;
  const mapH = 230;
  const mapPad = 18;
  const spanX = Math.max(stats.maxX - stats.minX, 1);
  const spanY = Math.max(stats.maxY - stats.minY, 1);
  const scaleMap = Math.min((mapW - mapPad * 2) / spanX, (mapH - mapPad * 2) / spanY);
  const offX = mapPad + (mapW - mapPad * 2 - spanX * scaleMap) * 0.5;
  const offY = mapPad + (mapH - mapPad * 2 - spanY * scaleMap) * 0.5;

  const mapX = (x: number) => offX + (x - stats.minX) * scaleMap;
  const mapY = (y: number) => mapH - (offY + (y - stats.minY) * scaleMap);

  // ---- 2. Speed + Cumulative Δt(s) Chart ----
  const chW = 540;
  const spdH = 118;
  const dtH = 82;
  const padL = 38;
  const padR = 12;
  const plotW = chW - padL - padR;

  const sx = (d: number) => padL + (d / stats.maxDist) * plotW;
  const sySpd = (v: number) =>
    10 + (1 - (v - stats.minSpd) / Math.max(stats.maxSpd - stats.minSpd, 1)) * (spdH - 22);
  const syDt = (dt: number) =>
    8 + (0.5 - dt / (2 * stats.maxAbsDt)) * (dtH - 18);
  const dtZeroY = syDt(0);

  const baseSpeedPath = trace
    .map((p, i) => `${i === 0 ? "M" : "L"}${sx(p.distance_m).toFixed(1)},${sySpd(p.base_speed_kmh).toFixed(1)}`)
    .join(" ");
  const headSpeedPath = trace
    .map((p, i) => `${i === 0 ? "M" : "L"}${sx(p.distance_m).toFixed(1)},${sySpd(p.head_speed_kmh).toFixed(1)}`)
    .join(" ");
  const dtPath = trace
    .map((p, i) => `${i === 0 ? "M" : "L"}${sx(p.distance_m).toFixed(1)},${syDt(p.delta_time_s).toFixed(1)}`)
    .join(" ");
  const dtAreaPath = `${dtPath} L${sx(trace[trace.length - 1].distance_m).toFixed(1)},${dtZeroY.toFixed(
    1
  )} L${sx(trace[0].distance_m).toFixed(1)},${dtZeroY.toFixed(1)} Z`;

  const handleChartMove = (e: React.MouseEvent<SVGSVGElement>) => {
    const rect = e.currentTarget.getBoundingClientRect();
    const relX = ((e.clientX - rect.left) / rect.width) * chW;
    const ratio = Math.max(0, Math.min(1, (relX - padL) / plotW));
    const idx = Math.min(trace.length - 1, Math.max(0, Math.round(ratio * (trace.length - 1))));
    setHoverIdx(idx);
  };

  // ---- 3. G-G Friction Envelope ----
  const ggS = 220;
  const ggMid = ggS / 2;
  const ggR = ggS / 2 - 20;
  const gx = (ay: number) => ggMid + (ay / stats.maxG) * ggR;
  const gy = (ax: number) => ggMid - (ax / stats.maxG) * ggR;

  const finalDt = trace[trace.length - 1].delta_time_s;

  return (
    <div className="charts-grid">
      {/* 2D GPS Circuit Map */}
      <div className="chart-panel">
        <div className="chart-head">
          <span className="mono" style={{ fontWeight: 600, color: "#e2e8f0" }}>
            {circuitName} — Circuit Map
          </span>
          <span className="mono" style={{ fontSize: 10.5 }}>
            <span style={{ color: "#10b981" }}>■ Gain</span>{" "}
            <span style={{ color: "#ef4444" }}>■ Loss</span>
          </span>
        </div>
        <svg viewBox={`0 0 ${mapW} ${mapH}`} style={{ width: "100%", height: 224 }}>
          {trace.slice(0, -1).map((p, i) => {
            const nxt = trace[i + 1];
            const segDt = nxt.delta_time_s - p.delta_time_s;
            const stroke =
              segDt < -0.0004 ? "#10b981" : segDt > 0.0004 ? "#ef4444" : "#64748b";
            return (
              <line
                key={i}
                x1={mapX(p.x_m)}
                y1={mapY(p.y_m)}
                x2={mapX(nxt.x_m)}
                y2={mapY(nxt.y_m)}
                stroke={stroke}
                strokeWidth={3.2}
                strokeLinecap="round"
              />
            );
          })}
          {/* Start/Finish pin */}
          <circle cx={mapX(trace[0].x_m)} cy={mapY(trace[0].y_m)} r={4.5} fill="#f8fafc" />
          {/* Synchronized cursor dot */}
          <circle
            cx={mapX(activePt.x_m)}
            cy={mapY(activePt.y_m)}
            r={5.5}
            fill="#38bdf8"
            stroke="#07090d"
            strokeWidth={2}
          />
        </svg>
      </div>

      {/* Synchronized Speed + Time Delta */}
      <div className="chart-panel">
        <div className="chart-head mono">
          <span style={{ color: "#e2e8f0", fontWeight: 600 }}>
            Speed (km/h) &amp; Δt(s) vs Distance
          </span>
          <span style={{ fontSize: 11 }}>
            s={activePt.distance_m.toFixed(0)}m · Base {activePt.base_speed_kmh.toFixed(1)} ·{" "}
            <span style={{ color: "#38bdf8" }}>Head {activePt.head_speed_kmh.toFixed(1)} km/h</span>{" "}
            ·{" "}
            <span style={{ color: activePt.delta_time_s <= 0 ? "#10b981" : "#ef4444" }}>
              Δt {activePt.delta_time_s >= 0 ? "+" : ""}
              {activePt.delta_time_s.toFixed(3)}s
            </span>
          </span>
        </div>

        <svg
          viewBox={`0 0 ${chW} ${spdH + dtH + 14}`}
          style={{ width: "100%", height: 224, cursor: "crosshair" }}
          onMouseMove={handleChartMove}
          onMouseLeave={() => setHoverIdx(null)}
        >
          {/* Speed panel grid */}
          {[0, 0.5, 1].map((f) => {
            const val = stats.minSpd + f * (stats.maxSpd - stats.minSpd);
            const y = sySpd(val);
            return (
              <g key={f}>
                <line x1={padL} y1={y} x2={chW - padR} y2={y} stroke="rgba(148,163,184,0.12)" />
                <text x={padL - 5} y={y + 3} textAnchor="end" fontSize="9.5" fill="#64748b">
                  {val.toFixed(0)}
                </text>
              </g>
            );
          })}
          <path d={baseSpeedPath} fill="none" stroke="#94a3b8" strokeWidth={1.5} strokeDasharray="4 3" />
          <path d={headSpeedPath} fill="none" stroke="#38bdf8" strokeWidth={2} />

          {/* Δt panel below */}
          <g transform={`translate(0, ${spdH + 6})`}>
            <line x1={padL} y1={dtZeroY} x2={chW - padR} y2={dtZeroY} stroke="rgba(148,163,184,0.3)" />
            <text x={padL - 5} y={dtZeroY + 3} textAnchor="end" fontSize="9.5" fill="#94a3b8">
              0.0
            </text>
            <text x={padL - 5} y={12} textAnchor="end" fontSize="9" fill="#ef4444">
              +{stats.maxAbsDt.toFixed(2)}
            </text>
            <text x={padL - 5} y={dtH - 4} textAnchor="end" fontSize="9" fill="#10b981">
              -{stats.maxAbsDt.toFixed(2)}
            </text>
            <path
              d={dtAreaPath}
              fill={finalDt <= 0 ? "rgba(16,185,129,0.18)" : "rgba(239,68,68,0.18)"}
            />
            <path
              d={dtPath}
              fill="none"
              stroke={finalDt <= 0 ? "#10b981" : "#ef4444"}
              strokeWidth={2}
            />
          </g>

          {/* Synchronized vertical crosshair */}
          <line
            x1={sx(activePt.distance_m)}
            y1={6}
            x2={sx(activePt.distance_m)}
            y2={spdH + dtH + 6}
            stroke="rgba(56,189,248,0.55)"
            strokeDasharray="3 3"
          />
          <circle
            cx={sx(activePt.distance_m)}
            cy={sySpd(activePt.head_speed_kmh)}
            r={3.5}
            fill="#38bdf8"
          />
          <circle
            cx={sx(activePt.distance_m)}
            cy={spdH + 6 + syDt(activePt.delta_time_s)}
            r={3.5}
            fill={activePt.delta_time_s <= 0 ? "#10b981" : "#ef4444"}
          />
        </svg>
      </div>

      {/* G-G Friction Envelope */}
      <div className="chart-panel">
        <div className="chart-head mono">
          <span style={{ color: "#e2e8f0", fontWeight: 600 }}>G-G Envelope</span>
          <span style={{ fontSize: 10.5 }}>±{stats.maxG}G</span>
        </div>
        <svg viewBox={`0 0 ${ggS} ${ggS}`} style={{ width: "100%", height: 224 }}>
          {[0.33, 0.66, 1.0].map((r, i) => (
            <circle
              key={i}
              cx={ggMid}
              cy={ggMid}
              r={ggR * r}
              fill="none"
              stroke="rgba(148,163,184,0.14)"
            />
          ))}
          <line x1={ggMid} y1={16} x2={ggMid} y2={ggS - 16} stroke="rgba(148,163,184,0.18)" />
          <line x1={16} y1={ggMid} x2={ggS - 16} y2={ggMid} stroke="rgba(148,163,184,0.18)" />
          {trace.map((pt, i) => (
            <g key={i}>
              <circle cx={gx(pt.base_ay_g)} cy={gy(pt.base_ax_g)} r={2} fill="rgba(148,163,184,0.45)" />
              <circle cx={gx(pt.head_ay_g)} cy={gy(pt.head_ax_g)} r={2.2} fill="rgba(56,189,248,0.8)" />
            </g>
          ))}
          <circle
            cx={gx(activePt.head_ay_g)}
            cy={gy(activePt.head_ax_g)}
            r={4.5}
            fill="#10b981"
            stroke="#07090d"
            strokeWidth={1.5}
          />
          <text x={ggMid} y={12} textAnchor="middle" fontSize="9.5" fill="#64748b">
            +Ax Accel
          </text>
          <text x={ggMid} y={ggS - 4} textAnchor="middle" fontSize="9.5" fill="#64748b">
            -Ax Brake
          </text>
        </svg>
      </div>
    </div>
  );
};
