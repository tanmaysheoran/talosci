import React,{ useMemo,useState } from "react";
import { gridDelta,tintBucket } from "./parameterDiff";
import { formatScalar,formatSigned,gridRange } from "./ParameterValue";
import { tintClass } from "./parameterDiff";
import type { GridDiffEntry } from "./ParameterCharts";
export interface GridProfileChartProps {
  oldGrid: number[][];
  newGrid: number[][];
  mode: "delta" | "head" | "base";
  label: string;
  hoveredCell: [number, number] | null;
  onHoverCell: (cell: [number, number] | null) => void;
}

export const GridProfileChart: React.FC<GridProfileChartProps> = ({
  oldGrid,
  newGrid,
  mode,
  label,
  hoveredCell,
  onHoverCell,
}) => {
  const rows = newGrid.length;
  const cols = newGrid[0]?.length ?? 0;
  const { delta, maxAbs } = useMemo(() => gridDelta(oldGrid, newGrid), [oldGrid, newGrid]);

  const w = 340;
  const h = 152;
  const padL = 58;
  const padR = 14;
  const padT = 14;
  const padB = 24;
  const plotW = w - padL - padR;
  const plotH = h - padT - padB;

  if (rows === 0 || cols === 0) return null;

  const xForRow = (r: number) =>
    rows === 1 ? padL + plotW / 2 : padL + (r / (rows - 1)) * plotW;

  const isDelta = mode === "delta";
  const bound = Math.max(maxAbs * 1.2, 1e-6);
  const yForDelta = (d: number) => padT + ((bound - d) / (2 * bound)) * plotH;

  let minVal = Infinity;
  let maxVal = -Infinity;
  if (!isDelta) {
    for (let r = 0; r < rows; r += 1) {
      for (let c = 0; c < cols; c += 1) {
        minVal = Math.min(minVal, oldGrid[r][c], newGrid[r][c]);
        maxVal = Math.max(maxVal, oldGrid[r][c], newGrid[r][c]);
      }
    }
  }
  const span = Math.max(maxVal - minVal, Math.abs(maxVal) * 0.02, 1e-5);
  const yMin = minVal - span * 0.18;
  const yMax = maxVal + span * 0.18;
  const yForVal = (v: number) => padT + (1 - (v - yMin) / Math.max(yMax - yMin, 1e-9)) * plotH;

  const ticks = isDelta ? [bound, 0, -bound] : [yMax, (yMin + yMax) / 2, yMin];
  const zeroY = yForDelta(0);
  const groupW = plotW / rows;
  const barSlot = Math.min(26, (groupW * 0.72) / Math.max(cols, 1));

  return (
    <div className="grid-chart-box">
      <div className="grid-chart-bar">
        <span className="grid-chart-subtitle">
          {isDelta ? "Cell shift (Δ) by station" : "Base (dashed) vs Head (solid)"}
        </span>
        <span className="grid-chart-series-legend">
          {Array.from({ length: Math.min(cols, 6) }, (_, c) => (
            <span key={c} className="grid-series-key">
              <span className={`grid-series-chip grid-series-bg-${c % 4}`} aria-hidden="true" />
              C{c + 1}
            </span>
          ))}
        </span>
      </div>
      <svg
        className="grid-profile-svg"
        viewBox={`0 0 ${w} ${h}`}
        role="img"
        aria-label={isDelta ? `${label} delta chart` : `${label} base versus head comparison chart`}
      >
        {ticks.map((tick, idx) => {
          const y = isDelta ? yForDelta(tick) : yForVal(tick);
          return (
            <g key={idx}>
              <line
                x1={padL}
                y1={y}
                x2={w - padR}
                y2={y}
                className={isDelta && idx === 1 ? "grid-axis-zero" : "grid-axis-line"}
              />
              <text x={padL - 6} y={y + 3} textAnchor="end" className="grid-axis-text">
                {isDelta ? (idx === 1 ? "0" : formatSigned(tick, 3)) : formatScalar(tick)}
              </text>
            </g>
          );
        })}

        {isDelta ? (
          delta.map((row, r) => {
            const centerX = padL + (r + 0.5) * groupW;
            const totalW = cols * barSlot + Math.max(cols - 1, 0) * 4;
            const startX = centerX - totalW / 2;
            return (
              <g key={r}>
                {row.map((d, c) => {
                  const yVal = yForDelta(d);
                  const rectY = Math.min(zeroY, yVal);
                  const rectH = Math.max(Math.abs(yVal - zeroY), 2);
                  const x = startX + c * (barSlot + 4);
                  const active = hoveredCell?.[0] === r && hoveredCell?.[1] === c;
                  return (
                    <rect
                      key={c}
                      x={x}
                      y={rectY}
                      width={barSlot}
                      height={rectH}
                      rx="2"
                      className={`grid-delta-bar grid-series-fill-${c % 4} ${active ? "is-active" : ""}`}
                      onMouseEnter={() => onHoverCell([r, c])}
                      onMouseLeave={() => onHoverCell(null)}
                    >
                      <title>{`R${r + 1} · C${c + 1}: Δ ${formatSigned(d, 5)} (${formatScalar(oldGrid[r][c])} → ${formatScalar(newGrid[r][c])})`}</title>
                    </rect>
                  );
                })}
                <text x={centerX} y={h - 6} textAnchor="middle" className="grid-axis-text">
                  R{r + 1}
                </text>
              </g>
            );
          })
        ) : (
          <>
            {Array.from({ length: cols }, (_, c) => {
              const basePts = oldGrid.map((row, r) => `${xForRow(r).toFixed(1)},${yForVal(row[c]).toFixed(1)}`);
              const headPts = newGrid.map((row, r) => `${xForRow(r).toFixed(1)},${yForVal(row[c]).toFixed(1)}`);
              const polyPts = [...headPts, ...[...basePts].reverse()].join(" ");
              return (
                <g key={c}>
                  {rows > 1 && (
                    <>
                      <polygon points={polyPts} className={`grid-band grid-series-fill-${c % 4}`} />
                      <polyline
                        points={basePts.join(" ")}
                        className={`grid-line-base grid-series-stroke-${c % 4} ${mode === "base" ? "is-emphasized" : ""}`}
                      />
                      <polyline
                        points={headPts.join(" ")}
                        className={`grid-line-head grid-series-stroke-${c % 4} ${mode === "head" ? "is-emphasized" : ""}`}
                      />
                    </>
                  )}
                  {newGrid.map((row, r) => {
                    const cx = xForRow(r);
                    const cyHead = yForVal(row[c]);
                    const cyBase = yForVal(oldGrid[r][c]);
                    const active = hoveredCell?.[0] === r && hoveredCell?.[1] === c;
                    return (
                      <g
                        key={r}
                        onMouseEnter={() => onHoverCell([r, c])}
                        onMouseLeave={() => onHoverCell(null)}
                      >
                        <circle
                          cx={cx}
                          cy={cyBase}
                          r={active ? 3.5 : 2.3}
                          className={`grid-point-base grid-series-stroke-${c % 4}`}
                        />
                        <circle
                          cx={cx}
                          cy={cyHead}
                          r={active ? 4.5 : 3}
                          className={`grid-point-head grid-series-fill-${c % 4} ${active ? "is-active" : ""}`}
                        >
                          <title>{`R${r + 1} · C${c + 1}: Base ${formatScalar(oldGrid[r][c])} → Head ${formatScalar(row[c])} (Δ ${formatSigned(delta[r][c], 5)})`}</title>
                        </circle>
                      </g>
                    );
                  })}
                </g>
              );
            })}
            {Array.from({ length: rows }, (_, r) => (
              <text key={r} x={xForRow(r)} y={h - 6} textAnchor="middle" className="grid-axis-text">
                R{r + 1}
              </text>
            ))}
          </>
        )}
      </svg>
    </div>
  );
};

export interface GridVisualPanelProps {
  oldGrid: number[][];
  newGrid: number[][];
  label: string;
  keyPath: string;
  mode: "delta" | "head" | "base";
  onModeChange: (mode: "delta" | "head" | "base") => void;
}

export const GridVisualPanel: React.FC<GridVisualPanelProps> = ({
  oldGrid,
  newGrid,
  label,
  keyPath,
  mode,
  onModeChange,
}) => {
  const [hoveredCell, setHoveredCell] = useState<[number, number] | null>(null);
  const cols = newGrid[0]?.length ?? 0;
  const { delta, mean, maxAbs } = useMemo(() => gridDelta(oldGrid, newGrid), [oldGrid, newGrid]);

  const hoveredInfo = hoveredCell
    ? {
        r: hoveredCell[0],
        c: hoveredCell[1],
        base: oldGrid[hoveredCell[0]]?.[hoveredCell[1]],
        head: newGrid[hoveredCell[0]]?.[hoveredCell[1]],
        d: delta[hoveredCell[0]]?.[hoveredCell[1]],
      }
    : null;

  return (
    <div className="grid-visual-panel">
      <div className="param-structured-bar">
        <div className="cad-seg-bar" role="group" aria-label={`${label} matrix view`}>
          {(["delta", "head", "base"] as const).map((m) => (
            <button
              key={m}
              type="button"
              aria-pressed={mode === m}
              className={`cad-seg-btn ${mode === m ? "is-active" : ""}`}
              onClick={() => onModeChange(m)}
            >
              {m === "delta" ? "Delta" : m === "head" ? "Head" : "Base"}
            </button>
          ))}
        </div>
        <span className="param-structured-range mono">
          {hoveredInfo
            ? `R${hoveredInfo.r + 1}·C${hoveredInfo.c + 1}: ${formatScalar(hoveredInfo.base)} → ${formatScalar(hoveredInfo.head)} (${formatSigned(hoveredInfo.d, 4)})`
            : mode === "delta"
              ? `Δ ${gridRange(delta)}`
              : gridRange(mode === "head" ? newGrid : oldGrid)}
        </span>
      </div>

      <div className="grid-visual-split">
        <div className="grid-matrix-pane">
          <div className="value-scroll value-scroll--compact">
            <table
              className="value-grid value-grid--compact"
              aria-label={`${keyPath} ${mode} matrix`}
            >
              <thead>
                <tr>
                  <th aria-label="Row" />
                  {Array.from({ length: cols }, (_, c) => (
                    <th key={c} scope="col">
                      C{c + 1}
                    </th>
                  ))}
                </tr>
              </thead>
              <tbody>
                {newGrid.map((row, r) => (
                  <tr key={r}>
                    <th scope="row">R{r + 1}</th>
                    {row.map((headVal, c) => {
                      const baseVal = oldGrid[r][c];
                      const d = delta[r][c];
                      const text =
                        mode === "delta"
                          ? formatSigned(d)
                          : formatScalar(mode === "head" ? headVal : baseVal);
                      const active = hoveredCell?.[0] === r && hoveredCell?.[1] === c;
                      const cellCls = [
                        mode === "delta" ? tintClass(tintBucket(d, maxAbs)) : "",
                        active ? "is-cell-hovered" : "",
                      ]
                        .filter(Boolean)
                        .join(" ");
                      return (
                        <td
                          key={c}
                          className={cellCls || undefined}
                          title={`Base: ${baseVal} → Head: ${headVal} (Δ ${formatSigned(d, 5)})`}
                          onMouseEnter={() => setHoveredCell([r, c])}
                          onMouseLeave={() => setHoveredCell(null)}
                        >
                          {text}
                        </td>
                      );
                    })}
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <div className="grid-stat-strip mono">
            <span>Mean Δ {formatSigned(mean, 4)}</span>
            <span>Peak |Δ| {formatScalar(maxAbs)}</span>
          </div>
        </div>

        <GridProfileChart
          oldGrid={oldGrid}
          newGrid={newGrid}
          mode={mode}
          label={label}
          hoveredCell={hoveredCell}
          onHoverCell={setHoveredCell}
        />
      </div>
    </div>
  );
};

export interface GridExplorerCardProps {
  grids: GridDiffEntry[];
  activeGridId: string | null;
  onSelectGrid: (id: string) => void;
}

export const GridExplorerCard: React.FC<GridExplorerCardProps> = ({
  grids,
  activeGridId,
  onSelectGrid,
}) => {
  const [mode, setMode] = useState<"delta" | "head" | "base">("head");

  if (grids.length === 0) return null;

  const active = grids.find((g) => g.id === activeGridId) ?? grids[0];

  return (
    <div className="param-chart-card">
      <div className="param-chart-head">
        <div className="param-chart-title-wrap">
          <h3 className="param-chart-title">Parameter matrices</h3>
          <span className="param-badge mono">
            {active.newGrid.length} × {active.newGrid[0]?.length ?? 0}
          </span>
        </div>
        {grids.length > 1 && (
          <div className="cad-seg-bar param-grid-tabs" role="tablist" aria-label="Select 2D matrix">
            {grids.map((g) => (
              <button
                key={g.id}
                type="button"
                role="tab"
                aria-selected={g.id === active.id}
                className={`cad-seg-btn ${g.id === active.id ? "is-active" : ""}`}
                onClick={() => onSelectGrid(g.id)}
              >
                {g.shortLabel}
              </button>
            ))}
          </div>
        )}
      </div>

      <GridVisualPanel
        oldGrid={active.oldGrid}
        newGrid={active.newGrid}
        label={active.label}
        keyPath={active.keyPath}
        mode={mode}
        onModeChange={setMode}
      />
    </div>
  );
};

