import React, { useMemo, useRef, useState } from "react";
import { ResizeHandle } from "../ui/ResizeHandle";
import type { TraceDiffPoint } from "../../types";

interface LapChartsProps {
  circuitName: string;
  trace: TraceDiffPoint[];
  loading?: boolean;
  cursor?: TraceDiffPoint;
  baseCursor?: TraceDiffPoint;
}

export const LapCharts: React.FC<LapChartsProps> = ({
  circuitName, trace, loading = false, cursor, baseCursor,
}) => {
  const [hoverIdx, setHoverIdx] = useState<number | null>(null);
  const deckRef = useRef<HTMLDivElement | null>(null);
  const [colWeights, setColWeights] = useState<[number, number, number]>([28, 46, 26]);

  const resizePair = (leftIdx: 0 | 1, deltaPx: number) => {
    const w = deckRef.current?.clientWidth ?? 1200;
    if (w <= 0) return;
    const dPct = (deltaPx / w) * 100;
    setColWeights((prev) => {
      const next: [number, number, number] = [...prev];
      const rightIdx = (leftIdx + 1) as 1 | 2;
      const sum = prev[leftIdx] + prev[rightIdx];
      const clampedL = Math.max(18, Math.min(sum - 18, prev[leftIdx] + dPct));
      next[leftIdx] = clampedL;
      next[rightIdx] = sum - clampedL;
      return next;
    });
  };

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
      <div className="chart-cell" style={{ color: "var(--ink-muted)" }}>
        No distance-aligned telemetry trace available for {circuitName}.
      </div>
    );
  }

  const activePt = cursor ?? (hoverIdx !== null ? trace[hoverIdx] : null) ?? trace[trace.length - 1];

  // 1. 2D Real-GPS Circuit Map
  const mapW = 300;
  const mapH = 228;
  const mapPad = 22;
  const spanX = Math.max(stats.maxX - stats.minX, 1);
  const spanY = Math.max(stats.maxY - stats.minY, 1);
  const scaleMap = Math.min((mapW - mapPad * 2) / spanX, (mapH - mapPad * 2) / spanY);
  const offX = mapPad + (mapW - mapPad * 2 - spanX * scaleMap) * 0.5;
  const offY = mapPad + (mapH - mapPad * 2 - spanY * scaleMap) * 0.5;

  const mapX = (x: number) => offX + (x - stats.minX) * scaleMap;
  const mapY = (y: number) => mapH - (offY + (y - stats.minY) * scaleMap);

  const trackOutlinePath = trace
    .map((p, i) => `${i === 0 ? "M" : "L"}${mapX(p.x_m).toFixed(1)},${mapY(p.y_m).toFixed(1)}`)
    .join(" ");

  // 2. Speed + Cumulative Δt(s) Chart (generous non-overlapping axis margins)
  const chW = 580;
  const spdH = 124;
  const gapY = 16;
  const dtH = 84;
  const padL = 48;
  const padR = 14;
  const plotW = chW - padL - padR;

  const sx = (d: number) => padL + (d / stats.maxDist) * plotW;
  const sySpd = (v: number) =>
    12 + (1 - (v - stats.minSpd) / Math.max(stats.maxSpd - stats.minSpd, 1)) * (spdH - 22);
  const syDt = (dt: number) => 12 + (0.5 - dt / (2 * stats.maxAbsDt)) * (dtH - 24);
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

  // 3. G-G Friction Envelope
  const ggS = 228;
  const ggMid = ggS / 2;
  const ggR = ggS / 2 - 26;
  const gx = (ay: number) => ggMid + (ay / stats.maxG) * ggR;
  const gy = (ax: number) => ggMid - (ax / stats.maxG) * ggR;

  const finalDt = trace[trace.length - 1].delta_time_s;

  return (
    <div
      ref={deckRef}
      className={`charts-deck surface-updatable ${baseCursor ? "charts-deck--replay" : ""} ${loading ? "is-loading" : ""}`}
    >
      {/* 1. Real-GPS 2D Circuit Map */}
      <div className="chart-cell chart-map" style={{ flex: `0 0 ${colWeights[0]}%` }}>
        <div className="chart-header-stack">
          <div className="chart-header-top">
            <span className="chart-title">{baseCursor ? "Track map" : `Track map · ${circuitName}`}</span>
            <span className="chart-readout">
              {baseCursor ? (
                <><span style={{ color: "var(--ink-primary)" }}>◇ Base</span> / <span style={{ color: "var(--accent-ink)" }}>● Head</span></>
              ) : (
                <><span className="delta-good">Gain</span> / <span className="delta-bad">Loss</span></>
              )}
            </span>
          </div>
          <div className="chart-readout">
            s = {activePt.distance_m.toFixed(0)} m · ({activePt.x_m.toFixed(0)}, {activePt.y_m.toFixed(0)}) m
          </div>
        </div>
        <svg className="track-map-plot" viewBox={`0 0 ${mapW} ${mapH}`} style={{ width: "100%", height: 220 }}>
          <path
            d={trackOutlinePath}
            fill="none"
            stroke="var(--chart-track-halo)"
            strokeWidth={7.5}
            strokeLinecap="round"
            strokeLinejoin="round"
          />
          {baseCursor ? (
            <path d={trackOutlinePath} fill="none" stroke="var(--chart-track-neutral)" strokeWidth={2}
              strokeLinejoin="round" strokeLinecap="round" />
          ) : trace.slice(0, -1).map((p, i) => {
            const nxt = trace[i + 1];
            const segDt = nxt.delta_time_s - p.delta_time_s;
            const stroke =
              segDt < -0.0004
                ? "var(--status-pass)"
                : segDt > 0.0004
                  ? "var(--status-fail)"
                  : "var(--chart-track-neutral)";
            return (
              <line
                key={i}
                x1={mapX(p.x_m)}
                y1={mapY(p.y_m)}
                x2={mapX(nxt.x_m)}
                y2={mapY(nxt.y_m)}
                stroke={stroke}
                strokeWidth={2.8}
                strokeLinecap="round"
              />
            );
          })}
          <circle
            cx={mapX(trace[0].x_m)}
            cy={mapY(trace[0].y_m)}
            r={4}
            fill="var(--ink-primary)"
            stroke="var(--bg-canvas)"
            strokeWidth={1.5}
          />
          {baseCursor && (
            <rect
              x={-5} y={-5} width={10} height={10}
              transform={`translate(${mapX(baseCursor.x_m)} ${mapY(baseCursor.y_m)}) rotate(45)`}
              fill="var(--ink-primary)" stroke="var(--bg-canvas)" strokeWidth={1.5}
              data-car="base"
            />
          )}
          <circle
            cx={mapX(activePt.x_m)}
            cy={mapY(activePt.y_m)}
            r={baseCursor ? 4 : 5.5}
            fill="var(--accent)"
            stroke="var(--ink-primary)"
            strokeWidth={baseCursor ? 1 : 1.8}
            data-car={baseCursor ? "head" : undefined}
          />
        </svg>
      </div>

      {!baseCursor && <ResizeHandle
        orientation="vertical"
        ariaLabel="Resize track map and speed chart"
        onDragDelta={(d) => resizePair(0, d)}
        onDoubleClickReset={() => setColWeights([28, 46, 26])}
      />}

      {/* 2. Synchronized Speed & Cumulative Δt(s) */}
      <div className="chart-cell chart-speed" style={{ flex: `0 0 ${colWeights[1]}%` }}>
        <div className="chart-header-stack">
          <div className="chart-header-top">
            <span className="chart-title">Speed (km/h) &amp; cumulative Δt (s)</span>
            <span className={`chart-readout ${activePt.delta_time_s <= 0 ? "delta-good" : "delta-bad"}`} style={{ fontWeight: 600 }}>
              Δt {activePt.delta_time_s >= 0 ? "+" : ""}
              {activePt.delta_time_s.toFixed(3)} s
            </span>
          </div>
          <div className="chart-readout">
            s = {activePt.distance_m.toFixed(0)} m · Base {activePt.base_speed_kmh.toFixed(1)} km/h · Head{" "}
            <strong style={{ color: "var(--ink-primary)" }}>
              {activePt.head_speed_kmh.toFixed(1)} km/h
            </strong>
          </div>
        </div>

        <svg
          viewBox={`0 0 ${chW} ${spdH + gapY + dtH}`}
          style={{ width: "100%", height: 220, cursor: cursor ? undefined : "crosshair" }}
          onMouseMove={cursor ? undefined : handleChartMove}
          onMouseLeave={cursor ? undefined : () => setHoverIdx(null)}
        >
          {[0, 0.5, 1].map((f) => {
            const val = stats.minSpd + f * (stats.maxSpd - stats.minSpd);
            const y = sySpd(val);
            return (
              <g key={f}>
                <line x1={padL} y1={y} x2={chW - padR} y2={y} stroke="var(--chart-grid)" />
                <text
                  x={padL - 8}
                  y={y}
                  textAnchor="end"
                  dominantBaseline="middle"
                  fontSize="10"
                  fill="var(--chart-text)"
                >
                  {val.toFixed(0)}
                </text>
              </g>
            );
          })}
          <path
            d={baseSpeedPath}
            fill="none"
            stroke="var(--chart-base-line)"
            strokeWidth={1.35}
            strokeDasharray="3 3"
          />
          <path d={headSpeedPath} fill="none" stroke="var(--chart-head-line)" strokeWidth={1.85} />

          <g transform={`translate(0, ${spdH + gapY})`}>
            <line x1={padL} y1={dtZeroY} x2={chW - padR} y2={dtZeroY} stroke="var(--chart-axis)" />
            <text
              x={padL - 8}
              y={12}
              textAnchor="end"
              dominantBaseline="middle"
              fontSize="9.5"
              fill="var(--status-fail-ink)"
            >
              +{stats.maxAbsDt.toFixed(2)}
            </text>
            <text
              x={padL - 8}
              y={dtZeroY}
              textAnchor="end"
              dominantBaseline="middle"
              fontSize="9.5"
              fill="var(--chart-text)"
            >
              0.0
            </text>
            <text
              x={padL - 8}
              y={dtH - 12}
              textAnchor="end"
              dominantBaseline="middle"
              fontSize="9.5"
              fill="var(--status-pass-ink)"
            >
              -{stats.maxAbsDt.toFixed(2)}
            </text>
            <path
              d={dtAreaPath}
              fill={finalDt <= 0 ? "var(--status-pass-bg)" : "var(--status-fail-bg)"}
            />
            <path
              d={dtPath}
              fill="none"
              stroke={finalDt <= 0 ? "var(--status-pass)" : "var(--status-fail)"}
              strokeWidth={1.8}
            />
          </g>

          <line
            x1={sx(activePt.distance_m)}
            y1={8}
            x2={sx(activePt.distance_m)}
            y2={spdH + gapY + dtH - 8}
            stroke="var(--accent)"
            strokeOpacity={0.55}
            strokeDasharray="2 2"
          />
          <circle
            cx={sx(activePt.distance_m)}
            cy={sySpd(activePt.head_speed_kmh)}
            r={3.5}
            fill="var(--accent)"
            stroke="var(--bg-canvas)"
            strokeWidth={1.2}
          />
          <circle
            cx={sx(activePt.distance_m)}
            cy={spdH + gapY + syDt(activePt.delta_time_s)}
            r={3.5}
            fill={activePt.delta_time_s <= 0 ? "var(--status-pass)" : "var(--status-fail)"}
            stroke="var(--bg-canvas)"
            strokeWidth={1.2}
          />
        </svg>
      </div>

      {!baseCursor && <ResizeHandle
        orientation="vertical"
        ariaLabel="Resize speed chart and G-G envelope"
        onDragDelta={(d) => resizePair(1, d)}
        onDoubleClickReset={() => setColWeights([28, 46, 26])}
      />}

      {/* 3. G-G Friction Envelope */}
      <div className="chart-cell chart-envelope" style={{ flex: `1 1 ${colWeights[2]}%` }}>
        <div className="chart-header-stack">
          <div className="chart-header-top">
            <span className="chart-title">G-G friction envelope</span>
            <span className="chart-readout">±{stats.maxG} g</span>
          </div>
          <div className="chart-readout">
            Ax {activePt.head_ax_g >= 0 ? "+" : ""}
            {activePt.head_ax_g.toFixed(2)} g · Ay {activePt.head_ay_g.toFixed(2)} g
          </div>
        </div>
        <svg viewBox={`0 0 ${ggS} ${ggS}`} style={{ width: "100%", height: 220 }}>
          {[0.33, 0.66, 1.0].map((r, i) => (
            <circle
              key={i}
              cx={ggMid}
              cy={ggMid}
              r={ggR * r}
              fill="none"
              stroke="var(--chart-grid)"
            />
          ))}
          <line x1={ggMid} y1={22} x2={ggMid} y2={ggS - 22} stroke="var(--chart-axis)" />
          <line x1={22} y1={ggMid} x2={ggS - 22} y2={ggMid} stroke="var(--chart-axis)" />
          {trace.map((pt, i) => (
            <g key={i}>
              <circle
                cx={gx(pt.base_ay_g)}
                cy={gy(pt.base_ax_g)}
                r={1.7}
                fill="var(--chart-base-line)"
                opacity={0.4}
              />
              <circle
                cx={gx(pt.head_ay_g)}
                cy={gy(pt.head_ax_g)}
                r={2.1}
                fill="var(--accent)"
                opacity={0.85}
              />
            </g>
          ))}
          <circle
            cx={gx(activePt.head_ay_g)}
            cy={gy(activePt.head_ax_g)}
            r={4.5}
            fill="var(--ink-primary)"
            stroke="var(--bg-canvas)"
            strokeWidth={1.5}
          />
          <text x={ggMid} y={12} textAnchor="middle" fontSize="10" fill="var(--chart-text)">
            Accel (+Ax)
          </text>
          <text x={ggMid} y={ggS - 6} textAnchor="middle" fontSize="10" fill="var(--chart-text)">
            Brake (-Ax)
          </text>
        </svg>
      </div>
    </div>
  );
};
