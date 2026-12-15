import React, { useMemo, useState } from "react";
import type { ForceSample, ResidualSample } from "../../types";

export interface ConvergenceChartsProps {
  residuals: ResidualSample[];
  forces: ForceSample[];
  live?: boolean;
}

const RESIDUAL_SERIES: Array<{ key: string; label: string; color: string }> = [
  { key: "p", label: "p", color: "#ef4444" },
  { key: "Ux", label: "Ux", color: "#3b82f6" },
  { key: "Uy", label: "Uy", color: "#06b6d4" },
  { key: "Uz", label: "Uz", color: "#8b5cf6" },
  { key: "k", label: "k", color: "#f59e0b" },
  { key: "omega", label: "ω", color: "#10b981" },
];

export function extractTelemetrySeries(
  events: Array<{ type?: string; meta?: Record<string, unknown> }>,
): { residuals: ResidualSample[]; forces: ForceSample[] } {
  const resByIter = new Map<number, ResidualSample>();
  const forceByIter = new Map<number, ForceSample>();

  for (const ev of events) {
    if (ev.type !== "telemetry" || !ev.meta) continue;
    const rawIter = Number(ev.meta.iteration);
    if (!Number.isFinite(rawIter)) continue;
    const resObj = ev.meta.residuals as Record<string, unknown> | undefined;
    if (resObj && typeof resObj === "object") {
      const cur: ResidualSample = { ...(resByIter.get(rawIter) ?? { iteration: rawIter }) };
      for (const [k, v] of Object.entries(resObj)) {
        const num = Number(v);
        if (Number.isFinite(num) && num > 0) cur[k] = num;
      }
      resByIter.set(rawIter, cur);
    }
    const fObj = ev.meta.forces as Record<string, unknown> | undefined;
    if (fObj && typeof fObj === "object") {
      const cl = Number(fObj.cl);
      const cd = Number(fObj.cd);
      const lod = Number(fObj.l_over_d);
      const fIter = Number(fObj.iteration ?? rawIter);
      if (Number.isFinite(cl) && Number.isFinite(cd)) {
        forceByIter.set(fIter, {
          iteration: fIter,
          cl,
          cd,
          cm_pitch: Number.isFinite(Number(fObj.cm_pitch)) ? Number(fObj.cm_pitch) : undefined,
          l_over_d: Number.isFinite(lod) ? lod : (-cl) / Math.max(Math.abs(cd), 1e-6),
        });
      }
    }
  }

  return {
    residuals: Array.from(resByIter.values()).sort((a, b) => a.iteration - b.iteration),
    forces: Array.from(forceByIter.values()).sort((a, b) => a.iteration - b.iteration),
  };
}

export const ConvergenceCharts: React.FC<ConvergenceChartsProps> = ({
  residuals,
  forces,
  live = false,
}) => {
  const [hoverIter, setHoverIter] = useState<number | null>(null);

  const resLayout = useMemo(() => {
    if (residuals.length === 0) return null;
    const minIter = residuals[0].iteration;
    const maxIter = Math.max(residuals[residuals.length - 1].iteration, minIter + 1);
    let minLog = -5;
    let maxLog = 0;
    for (const r of residuals) {
      for (const s of RESIDUAL_SERIES) {
        const v = r[s.key];
        if (typeof v === "number" && v > 0) {
          const lg = Math.log10(v);
          minLog = Math.min(minLog, Math.floor(lg));
          maxLog = Math.max(maxLog, Math.ceil(lg));
        }
      }
    }
    minLog = Math.max(minLog, -8);
    maxLog = Math.min(maxLog, 1);
    return { minIter, maxIter, minLog, maxLog };
  }, [residuals]);

  const forceLayout = useMemo(() => {
    if (forces.length === 0) return null;
    const minIter = forces[0].iteration;
    const maxIter = Math.max(forces[forces.length - 1].iteration, minIter + 1);
    let minVal = Infinity;
    let maxVal = -Infinity;
    for (const f of forces) {
      minVal = Math.min(minVal, f.cl, f.cd);
      maxVal = Math.max(maxVal, f.cl, f.cd);
    }
    const pad = Math.max((maxVal - minVal) * 0.15, 0.1);
    return { minIter, maxIter, minVal: minVal - pad, maxVal: maxVal + pad };
  }, [forces]);

  if (!resLayout && !forceLayout) return null;

  const w = 460;
  const h = 196;
  const padL = 52;
  const padR = 14;
  const padT = 14;
  const padB = 26;
  const plotW = w - padL - padR;
  const plotH = h - padT - padB;

  const latestRes = residuals[residuals.length - 1] ?? null;
  const latestForce = forces[forces.length - 1] ?? null;
  const activeRes =
    hoverIter !== null
      ? residuals.reduce<ResidualSample | null>((best, r) => {
          if (!best) return r;
          return Math.abs(r.iteration - hoverIter) < Math.abs(best.iteration - hoverIter) ? r : best;
        }, null)
      : latestRes;

  const resX = (it: number) =>
    resLayout
      ? padL + ((it - resLayout.minIter) / Math.max(resLayout.maxIter - resLayout.minIter, 1)) * plotW
      : padL;
  const resY = (val: number) => {
    if (!resLayout) return padT;
    const lg = Math.max(resLayout.minLog, Math.min(resLayout.maxLog, Math.log10(Math.max(val, 1e-12))));
    return padT + (1 - (lg - resLayout.minLog) / Math.max(resLayout.maxLog - resLayout.minLog, 1)) * plotH;
  };

  const fX = (it: number) =>
    forceLayout
      ? padL + ((it - forceLayout.minIter) / Math.max(forceLayout.maxIter - forceLayout.minIter, 1)) * plotW
      : padL;
  const fY = (val: number) => {
    if (!forceLayout) return padT;
    return padT + (1 - (val - forceLayout.minVal) / Math.max(forceLayout.maxVal - forceLayout.minVal, 1e-6)) * plotH;
  };

  const logTicks: number[] = [];
  if (resLayout) {
    for (let p = resLayout.minLog; p <= resLayout.maxLog; p++) {
      logTicks.push(p);
    }
  }

  return (
    <section className="section-panel convergence-panel">
      <div className="section-panel-head">
        <span className="section-panel-title">
          CFD Convergence {live ? "· Live" : ""}
        </span>
        <div className="pill-list">
          {activeRes && (
            <span className="pill mono">
              iter {Math.round(activeRes.iteration)}
              {typeof activeRes.p === "number" ? ` · p=${activeRes.p.toExponential(1)}` : ""}
              {typeof activeRes.Ux === "number" ? ` · Ux=${activeRes.Ux.toExponential(1)}` : ""}
            </span>
          )}
          {latestForce && (
            <span className="pill pill-accent mono">
              Cl={latestForce.cl.toFixed(3)} · Cd={latestForce.cd.toFixed(3)} · L/D={latestForce.l_over_d.toFixed(2)}
            </span>
          )}
        </div>
      </div>

      <div className="convergence-grid">
        {resLayout && (
          <div className="convergence-card">
            <div className="convergence-card-head">
              <strong>Solver residuals (log₁₀)</strong>
              <div className="convergence-legend">
                {RESIDUAL_SERIES.filter((s) => residuals.some((r) => typeof r[s.key] === "number")).map((s) => (
                  <span key={s.key} className="convergence-legend-item">
                    <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
                      <rect width="10" height="10" rx="2" fill={s.color} />
                    </svg>
                    {s.label}
                  </span>
                ))}
              </div>
            </div>
            <svg
              viewBox={`0 0 ${w} ${h}`}
              className="convergence-svg"
              role="img"
              aria-label="CFD solver residual convergence chart"
              onMouseMove={(e) => {
                const rect = e.currentTarget.getBoundingClientRect();
                const rx = ((e.clientX - rect.left) / Math.max(rect.width, 1)) * w;
                const u = Math.max(0, Math.min(1, (rx - padL) / plotW));
                setHoverIter(resLayout.minIter + u * (resLayout.maxIter - resLayout.minIter));
              }}
              onMouseLeave={() => setHoverIter(null)}
            >
              {logTicks.map((p) => {
                const y = resY(10 ** p);
                return (
                  <g key={p}>
                    <line x1={padL} y1={y} x2={w - padR} y2={y} className="conv-grid-line" />
                    <text x={padL - 6} y={y + 3} textAnchor="end" className="conv-axis-label">
                      1e{p}
                    </text>
                  </g>
                );
              })}
              {resLayout.minLog <= -4 && resLayout.maxLog >= -4 && (
                <line
                  x1={padL}
                  y1={resY(1e-4)}
                  x2={w - padR}
                  y2={resY(1e-4)}
                  className="conv-target-line"
                />
              )}
              {RESIDUAL_SERIES.map((series) => {
                const pts = residuals
                  .filter((r) => typeof r[series.key] === "number" && (r[series.key] as number) > 0)
                  .map((r, idx) => `${idx === 0 ? "M" : "L"}${resX(r.iteration).toFixed(1)},${resY(r[series.key] as number).toFixed(1)}`)
                  .join(" ");
                if (!pts) return null;
                return (
                  <path
                    key={series.key}
                    d={pts}
                    fill="none"
                    stroke={series.color}
                    strokeWidth={1.75}
                    strokeLinejoin="round"
                  />
                );
              })}
              <text x={padL} y={h - 6} className="conv-axis-label">
                {Math.round(resLayout.minIter)}
              </text>
              <text x={w - padR} y={h - 6} textAnchor="end" className="conv-axis-label">
                iter {Math.round(resLayout.maxIter)}
              </text>
            </svg>
          </div>
        )}

        {forceLayout && (
          <div className="convergence-card">
            <div className="convergence-card-head">
              <strong>Force coefficients (Cl / Cd)</strong>
              <div className="convergence-legend">
                <span className="convergence-legend-item">
                  <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
                    <rect width="10" height="10" rx="2" fill="#2563eb" />
                  </svg>
                  Cl
                </span>
                <span className="convergence-legend-item">
                  <svg width="10" height="10" viewBox="0 0 10 10" aria-hidden="true">
                    <rect width="10" height="10" rx="2" fill="#d97706" />
                  </svg>
                  Cd
                </span>
              </div>
            </div>
            <svg
              viewBox={`0 0 ${w} ${h}`}
              className="convergence-svg"
              role="img"
              aria-label="CFD force coefficient history chart"
            >
              {[0, 0.25, 0.5, 0.75, 1].map((frac) => {
                const val = forceLayout.minVal + frac * (forceLayout.maxVal - forceLayout.minVal);
                const y = fY(val);
                return (
                  <g key={frac}>
                    <line x1={padL} y1={y} x2={w - padR} y2={y} className="conv-grid-line" />
                    <text x={padL - 6} y={y + 3} textAnchor="end" className="conv-axis-label">
                      {val.toFixed(2)}
                    </text>
                  </g>
                );
              })}
              <path
                d={forces
                  .map((f, idx) => `${idx === 0 ? "M" : "L"}${fX(f.iteration).toFixed(1)},${fY(f.cl).toFixed(1)}`)
                  .join(" ")}
                fill="none"
                stroke="#2563eb"
                strokeWidth={2}
                strokeLinejoin="round"
              />
              <path
                d={forces
                  .map((f, idx) => `${idx === 0 ? "M" : "L"}${fX(f.iteration).toFixed(1)},${fY(f.cd).toFixed(1)}`)
                  .join(" ")}
                fill="none"
                stroke="#d97706"
                strokeWidth={2}
                strokeLinejoin="round"
              />
              <text x={padL} y={h - 6} className="conv-axis-label">
                {Math.round(forceLayout.minIter)}
              </text>
              <text x={w - padR} y={h - 6} textAnchor="end" className="conv-axis-label">
                iter {Math.round(forceLayout.maxIter)}
              </text>
            </svg>
          </div>
        )}
      </div>
    </section>
  );
};
