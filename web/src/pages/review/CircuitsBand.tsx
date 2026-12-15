import React, { useMemo } from "react";
import { LapCharts } from "../../components/charts/LapCharts";
import { DeltaBar } from "../../components/diff/ParameterDiffTable";
import { humanizeCircuit, humanizeIdentifier } from "../../core/formatLabel";
import type { CircuitDiffRow, MetricDelta, TraceDiffPoint } from "../../types";

export interface CircuitsBandProps {
  id?: string;
  circuits: CircuitDiffRow[];
  weightedLap: MetricDelta | null;
  selectedCircuit: string;
  onSelectCircuit: (circuit: string) => void;
  activeTrace: TraceDiffPoint[];
  loading: boolean;
}

function fmtSigned(v: number | null | undefined, digits = 3, unit = ""): string {
  if (v === null || v === undefined) return "—";
  const sign = v > 0 ? "+" : "";
  return `${sign}${v.toFixed(digits)}${unit}`;
}

export const CircuitsBand: React.FC<CircuitsBandProps> = ({
  id = "review-circuits",
  circuits,
  weightedLap,
  selectedCircuit,
  onSelectCircuit,
  activeTrace,
  loading,
}) => {
  const sectorCount = useMemo(
    () => circuits.reduce((max, row) => Math.max(max, row.delta_sectors_s.length), 0),
    [circuits],
  );

  const maxAbsLapDelta = useMemo(() => {
    let max = 0;
    for (const c of circuits) {
      if (c.delta_lap_time_s !== null) {
        const abs = Math.abs(c.delta_lap_time_s);
        if (abs > max) max = abs;
      }
    }
    return max;
  }, [circuits]);

  if (circuits.length === 0) return null;

  const wDelta = weightedLap?.delta ?? null;
  const wDeltaCls =
    wDelta === null
      ? "delta-neutral"
      : wDelta < -1e-4
        ? "delta-good"
        : wDelta > 1e-4
          ? "delta-bad"
          : "delta-neutral";

  return (
    <section
      id={id}
      className={`telemetry-band surface-updatable ${loading ? "is-loading" : ""}`}
      aria-label="Lap simulation"
    >
      <div className="band-header band-header--slim">
        <span className="band-title">Lap simulation</span>
        <div className="band-header-meta">
          {weightedLap?.head !== null && weightedLap?.head !== undefined && (
            <span className="band-weighted-lap mono">
              <span>{weightedLap.head.toFixed(3)} s</span>
              {wDelta !== null && (
                <span className={wDeltaCls}> ({fmtSigned(wDelta, 3)})</span>
              )}
            </span>
          )}
          <span className="band-solver-tag mono">Rust QSS G-G-V RK2</span>
        </div>
      </div>

      <div className="circuits-table-wrap">
        <table className="data-table data-table--compact mono circuits-table">
          <thead>
            <tr>
              <th scope="col" className="circuits-col-name">Circuit</th>
              <th scope="col" className="circuits-col-fit">Suite</th>
              <th scope="col" className="right circuits-col-fit">Base (s)</th>
              <th scope="col" className="right circuits-col-fit">Head (s)</th>
              <th scope="col" className="right circuits-col-fit">Lap Δ</th>
              {Array.from({ length: sectorCount }, (_, idx) => (
                <th key={idx} scope="col" className="right circuits-col-fit">
                  S{idx + 1}
                </th>
              ))}
              <th scope="col" className="right circuits-col-fit">Top speed</th>
              <th scope="col" className="right circuits-col-fit">Peak lateral</th>
            </tr>
          </thead>
          <tbody>
            {circuits.map((c) => {
              const dt = c.delta_lap_time_s;
              const dtTone: "good" | "bad" | "neutral" =
                dt === null
                  ? "neutral"
                  : dt < -1e-4
                    ? "good"
                    : dt > 1e-4
                      ? "bad"
                      : "neutral";
              const dtCls = `delta-${dtTone}`;
              const isSel = c.circuit === selectedCircuit;
              const latTitle =
                c.base_max_lat_g !== null ? `was ${c.base_max_lat_g.toFixed(2)} g` : undefined;

              return (
                <tr
                  key={c.circuit}
                  className={`is-clickable ${isSel ? "is-selected" : ""}`}
                  onClick={() => onSelectCircuit(c.circuit)}
                >
                  <td className="circuits-name-cell">
                    <button
                      className="circuit-row-action"
                      type="button"
                      aria-pressed={isSel}
                      title="Show telemetry"
                    >
                      {humanizeCircuit(c.circuit)}
                    </button>
                  </td>
                  <td className="circuits-suite-cell circuits-col-fit" title={c.category}>
                    {humanizeIdentifier(c.category)}
                  </td>
                  <td className="right circuits-col-fit">
                    {c.base_lap_time_s?.toFixed(3) ?? "—"}
                  </td>
                  <td className="right circuits-col-fit">
                    {c.head_lap_time_s?.toFixed(3) ?? "—"}
                  </td>
                  <td className={`right circuits-col-fit circuits-delta-cell ${dtCls}`}>
                    <span className="circuits-delta-wrap">
                      <span>{fmtSigned(dt, 3, " s")}</span>
                      {dt !== null && maxAbsLapDelta > 0 && (
                        <span className="circuits-delta-bar">
                          <DeltaBar
                            value={dt}
                            maxAbs={maxAbsLapDelta}
                            capAt100={false}
                            tone={dtTone}
                          />
                        </span>
                      )}
                    </span>
                  </td>
                  {Array.from({ length: sectorCount }, (_, idx) => {
                    const s = c.delta_sectors_s[idx];
                    if (s === undefined) {
                      return <td key={idx} className="right circuits-col-fit" />;
                    }
                    const sCls =
                      s < -1e-4 ? "delta-good" : s > 1e-4 ? "delta-bad" : "delta-neutral";
                    return (
                      <td key={idx} className={`right circuits-col-fit ${sCls}`}>
                        {s >= 0 ? "+" : ""}
                        {s.toFixed(3)}
                      </td>
                    );
                  })}
                  <td className="right circuits-col-fit">
                    {c.head_top_speed_kmh?.toFixed(1) ?? "—"}{" "}
                    {c.delta_top_speed_kmh !== null && (
                      <span
                        className={
                          c.delta_top_speed_kmh > 0.05
                            ? "delta-good"
                            : c.delta_top_speed_kmh < -0.05
                              ? "delta-bad"
                              : "delta-neutral"
                        }
                      >
                        ({c.delta_top_speed_kmh >= 0 ? "+" : ""}
                        {c.delta_top_speed_kmh.toFixed(1)})
                      </span>
                    )}
                  </td>
                  <td className="right circuits-col-fit" title={latTitle}>
                    {c.head_max_lat_g?.toFixed(2) ?? "—"} g
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>

      {selectedCircuit && (
        <LapCharts circuitName={humanizeCircuit(selectedCircuit)} trace={activeTrace} loading={loading} />
      )}
    </section>
  );
};
