import React, { useMemo, useState } from "react";
import { humanizeFileTag, humanizeIdentifier, humanizeKeyPath } from "../../core/formatLabel";
import type { FileDiff, ParamDiff } from "../../types";
import { barFraction, classify, formatPair, formatPct, gridDelta, tintBucket } from "./parameterDiff";
import { formatScalar, formatSigned, gridRange } from "./ParameterValue";

export interface ImpactItem {
  id: string;
  filePath: string;
  keyPath: string;
  label: string;
  section: "input" | "output";
  kind: "scalar" | "grid";
  baseText: string;
  headText: string;
  deltaText: string;
  pct: number;
}

export interface GridDiffEntry {
  id: string;
  filePath: string;
  keyPath: string;
  label: string;
  shortLabel: string;
  oldGrid: number[][];
  newGrid: number[][];
}

function gridMean(grid: number[][]): number {
  let sum = 0;
  let count = 0;
  for (const row of grid) {
    for (const v of row) {
      sum += v;
      count += 1;
    }
  }
  return count > 0 ? sum / count : 0;
}

export function extractParameterImpact(
  inputs: FileDiff[],
  outputs: FileDiff[],
): { items: ImpactItem[]; grids: GridDiffEntry[] } {
  const items: ImpactItem[] = [];
  const grids: GridDiffEntry[] = [];

  const processList = (list: FileDiff[], section: "input" | "output") => {
    for (const file of list) {
      for (const diff of file.param_diffs ?? []) {
        const kind = classify(diff);
        if (kind === "grid") {
          const oldGrid = diff.old_value as number[][];
          const newGrid = diff.new_value as number[][];
          const baseMean = gridMean(oldGrid);
          const headMean = gridMean(newGrid);
          const meanDiff = headMean - baseMean;
          const pct = Math.abs(baseMean) > 1e-12 ? (meanDiff / Math.abs(baseMean)) * 100 : 0;
          const [baseText, headText] = formatPair(baseMean, headMean);
          grids.push({
            id: `${file.path}::${diff.key_path}`,
            filePath: file.path,
            keyPath: diff.key_path,
            label: humanizeKeyPath(diff.key_path),
            shortLabel: humanizeKeyPath(diff.key_path, { compact: true }),
            oldGrid,
            newGrid,
          });
          if (Number.isFinite(pct) && Math.abs(meanDiff) > 0) {
            items.push({
              id: `${file.path}::${diff.key_path}`,
              filePath: file.path,
              keyPath: diff.key_path,
              label: `${humanizeKeyPath(diff.key_path, { compact: true })} (mean)`,
              section,
              kind: "grid",
              baseText,
              headText,
              deltaText: formatSigned(meanDiff),
              pct,
            });
          }
          continue;
        }

        if (
          kind === "scalar" &&
          diff.change === "modified" &&
          typeof diff.old_value === "number" &&
          typeof diff.new_value === "number" &&
          Number.isFinite(diff.old_value) &&
          Number.isFinite(diff.new_value)
        ) {
          const numericDelta =
            typeof diff.numeric_delta === "number" && Number.isFinite(diff.numeric_delta)
              ? diff.numeric_delta
              : diff.new_value - diff.old_value;
          const pct =
            typeof diff.pct_delta === "number" && Number.isFinite(diff.pct_delta)
              ? diff.pct_delta
              : Math.abs(diff.old_value) > 1e-12
                ? (numericDelta / Math.abs(diff.old_value)) * 100
                : null;
          if (pct === null || !Number.isFinite(pct)) continue;
          const [baseText, headText] = formatPair(diff.old_value, diff.new_value);
          items.push({
            id: `${file.path}::${diff.key_path}`,
            filePath: file.path,
            keyPath: diff.key_path,
            label: humanizeKeyPath(diff.key_path, { compact: true }),
            section,
            kind: "scalar",
            baseText,
            headText,
            deltaText: formatSigned(numericDelta),
            pct,
          });
        }
      }
    }
  };

  processList(inputs, "input");
  processList(outputs, "output");

  // Disambiguate identically named grids or metrics coming from different files
  const gridLabelCounts = new Map<string, number>();
  for (const g of grids) {
    gridLabelCounts.set(g.shortLabel, (gridLabelCounts.get(g.shortLabel) ?? 0) + 1);
  }
  for (const g of grids) {
    if ((gridLabelCounts.get(g.shortLabel) ?? 0) > 1) {
      g.shortLabel = `${g.shortLabel} (${humanizeFileTag(g.filePath)})`;
    }
  }

  const itemLabelCounts = new Map<string, number>();
  for (const item of items) {
    itemLabelCounts.set(item.label, (itemLabelCounts.get(item.label) ?? 0) + 1);
  }
  for (const item of items) {
    if ((itemLabelCounts.get(item.label) ?? 0) > 1) {
      item.label = `${item.label} · ${humanizeFileTag(item.filePath)}`;
    }
  }

  // Keep inputs first (sorted by |pct| desc), then outputs (sorted by |pct| desc)
  items.sort((a, b) => {
    if (a.section !== b.section) return a.section === "input" ? -1 : 1;
    return Math.abs(b.pct) - Math.abs(a.pct);
  });

  return { items, grids };
}

function tintClass(bucket: number): string {
  if (bucket > 0) return `tint-pos-${bucket}`;
  if (bucket < 0) return `tint-neg-${Math.abs(bucket)}`;
  return "tint-zero";
}

export interface ParameterImpactChartProps {
  items: ImpactItem[];
  activeId?: string | null;
  onSelectItem?: (item: ImpactItem) => void;
}

export const ParameterImpactChart: React.FC<ParameterImpactChartProps> = ({
  items,
  activeId,
  onSelectItem,
}) => {
  const [showAll, setShowAll] = useState(false);
  const [hovered, setHovered] = useState<ImpactItem | null>(null);

  const visibleItems = showAll ? items : items.slice(0, 8);
  const maxAbsPct = useMemo(() => {
    let max = 0;
    for (const item of items) {
      const abs = Math.abs(item.pct);
      if (abs > max) max = abs;
    }
    return max;
  }, [items]);

  if (items.length === 0) return null;

  const axisCap = Math.min(Math.max(maxAbsPct, 1), 100);
  const axisLabel = maxAbsPct > 100 ? "100%+" : `${axisCap >= 10 ? axisCap.toFixed(0) : axisCap.toFixed(1)}%`;

  return (
    <div className="param-chart-card">
      <div className="param-chart-head">
        <div className="param-chart-title-wrap">
          <h3 className="param-chart-title">Parameter impact (Δ%)</h3>
          <span className="param-chart-legend">
            <span className="param-legend-item">
              <span className="param-legend-swatch param-legend-swatch--input" aria-hidden="true" />
              Input
            </span>
            <span className="param-legend-item">
              <span className="param-legend-swatch param-legend-swatch--output" aria-hidden="true" />
              Output
            </span>
          </span>
        </div>
        <span className="param-chart-readout mono">
          {hovered
            ? `${hovered.baseText} → ${hovered.headText} (${hovered.deltaText})`
            : `${items.length} numeric ${items.length === 1 ? "shift" : "shifts"}`}
        </span>
      </div>

      <div className="impact-axis-bar mono" aria-hidden="true">
        <span className="impact-axis-spacer" />
        <span className="impact-axis-ticks">
          <span>−{axisLabel}</span>
          <span>0%</span>
          <span>+{axisLabel}</span>
        </span>
        <span className="impact-axis-end" />
      </div>

      <div className="impact-list" role="list" aria-label="Parameter percent changes">
        {visibleItems.map((item) => {
          const { fraction, clipped } = barFraction(item.pct, maxAbsPct);
          const half = 76;
          const mid = 84;
          const barW = Math.max(fraction > 0 ? 3 : 0, fraction * half);
          const isPos = item.pct >= 0;
          const x = isPos ? mid : mid - barW;
          const dotX = isPos ? mid + barW : mid - barW;
          const isSelected = activeId === item.id;
          const barCls =
            item.section === "input"
              ? "impact-bar--input"
              : isPos
                ? "impact-bar--pos"
                : "impact-bar--neg";

          return (
            <button
              key={item.id}
              type="button"
              role="listitem"
              className={`impact-row ${isSelected ? "is-selected" : ""}`}
              title={`${item.filePath} · ${item.keyPath}: ${item.baseText} → ${item.headText} (${formatPct(item.pct)})`}
              onMouseEnter={() => setHovered(item)}
              onMouseLeave={() => setHovered((cur) => (cur?.id === item.id ? null : cur))}
              onFocus={() => setHovered(item)}
              onBlur={() => setHovered((cur) => (cur?.id === item.id ? null : cur))}
              onClick={() => onSelectItem?.(item)}
            >
              <span className="impact-row-label">
                <span
                  className={`impact-kind-dot impact-kind-dot--${item.section}`}
                  aria-hidden="true"
                />
                <span className="impact-row-name">{item.label}</span>
              </span>

              <svg
                className={`impact-svg ${barCls}`}
                viewBox="0 0 168 18"
                aria-hidden="true"
              >
                <line className="impact-grid-line" x1="8" y1="9" x2="160" y2="9" />
                <line className="impact-zero-line" x1={mid} y1="2" x2={mid} y2="16" />
                {barW > 0 && (
                  <>
                    <rect className="impact-fill" x={x} y="6" width={barW} height="6" rx="2" />
                    <circle className="impact-dot" cx={dotX} cy="9" r="3.2" />
                  </>
                )}
                {clipped && isPos && (
                  <polygon className="impact-notch" points="161,5 167,9 161,13" />
                )}
                {clipped && !isPos && (
                  <polygon className="impact-notch" points="7,5 1,9 7,13" />
                )}
              </svg>

              <span className="impact-row-values mono">
                <span className="impact-row-pct">{formatPct(item.pct)}</span>
                <span className="impact-row-pair">
                  {item.baseText} → {item.headText}
                </span>
              </span>
            </button>
          );
        })}
      </div>

      {items.length > 8 && (
        <div className="param-chart-footer">
          <button
            type="button"
            className="btn btn-sm"
            onClick={() => setShowAll((v) => !v)}
          >
            {showAll ? "Show top 8" : `Show all ${items.length} parameters`}
          </button>
        </div>
      )}
    </div>
  );
};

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

  if (mode === "delta") {
    const bound = Math.max(maxAbs * 1.2, 1e-6);
    const yForDelta = (d: number) => padT + ((bound - d) / (2 * bound)) * plotH;
    const zeroY = yForDelta(0);
    const groupW = plotW / rows;
    const barSlot = Math.min(26, (groupW * 0.72) / Math.max(cols, 1));

    return (
      <div className="grid-chart-box">
        <div className="grid-chart-bar">
          <span className="grid-chart-subtitle">Cell shift (Δ) by station</span>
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
          aria-label={`${label} delta chart`}
        >
          {[bound, 0, -bound].map((tick, idx) => {
            const y = yForDelta(tick);
            return (
              <g key={idx}>
                <line
                  x1={padL}
                  y1={y}
                  x2={w - padR}
                  y2={y}
                  className={idx === 1 ? "grid-axis-zero" : "grid-axis-line"}
                />
                <text x={padL - 6} y={y + 3} textAnchor="end" className="grid-axis-text">
                  {idx === 1 ? "0" : formatSigned(tick, 3)}
                </text>
              </g>
            );
          })}

          {delta.map((row, r) => {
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
          })}
        </svg>
      </div>
    );
  }

  // Head / Base comparison curve plot (always overlays dashed Base + solid Head)
  let minVal = Infinity;
  let maxVal = -Infinity;
  for (let r = 0; r < rows; r += 1) {
    for (let c = 0; c < cols; c += 1) {
      minVal = Math.min(minVal, oldGrid[r][c], newGrid[r][c]);
      maxVal = Math.max(maxVal, oldGrid[r][c], newGrid[r][c]);
    }
  }
  const span = Math.max(maxVal - minVal, Math.abs(maxVal) * 0.02, 1e-5);
  const yMin = minVal - span * 0.18;
  const yMax = maxVal + span * 0.18;
  const yForVal = (v: number) => padT + (1 - (v - yMin) / Math.max(yMax - yMin, 1e-9)) * plotH;
  const ticks = [yMax, (yMin + yMax) / 2, yMin];

  return (
    <div className="grid-chart-box">
      <div className="grid-chart-bar">
        <span className="grid-chart-subtitle">Base (dashed) vs Head (solid)</span>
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
        aria-label={`${label} base versus head comparison chart`}
      >
        {ticks.map((tick, idx) => {
          const y = yForVal(tick);
          return (
            <g key={idx}>
              <line x1={padL} y1={y} x2={w - padR} y2={y} className="grid-axis-line" />
              <text x={padL - 6} y={y + 3} textAnchor="end" className="grid-axis-text">
                {formatScalar(tick)}
              </text>
            </g>
          );
        })}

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
          <h3 className="param-chart-title">Aero map matrices</h3>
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

export interface RecordsSeriesChartProps {
  oldRecords: Record<string, unknown>[];
  newRecords: Record<string, unknown>[];
  changedColumns: Set<string>;
  label: string;
}

export const RecordsSeriesChart: React.FC<RecordsSeriesChartProps> = ({
  oldRecords,
  newRecords,
  changedColumns,
  label,
}) => {
  const numericChanged = useMemo(() => {
    return Array.from(changedColumns).filter((col) =>
      newRecords.some((r) => typeof r[col] === "number" && Number.isFinite(r[col] as number)),
    );
  }, [changedColumns, newRecords]);

  const [selectedCol, setSelectedCol] = useState("");
  const activeCol = numericChanged.includes(selectedCol) ? selectedCol : numericChanged[0];

  if (!activeCol || newRecords.length < 2) return null;

  const baseVals = oldRecords.map((r) => (typeof r[activeCol] === "number" ? (r[activeCol] as number) : null));
  const headVals = newRecords.map((r) => (typeof r[activeCol] === "number" ? (r[activeCol] as number) : null));
  const allVals = [...baseVals, ...headVals].filter((v): v is number => v !== null && Number.isFinite(v));
  if (allVals.length < 2) return null;

  const min = Math.min(...allVals);
  const max = Math.max(...allVals);
  const span = Math.max(max - min, Math.abs(max) * 0.02, 1e-5);
  const yMin = min - span * 0.16;
  const yMax = max + span * 0.16;

  const w = 340;
  const h = 112;
  const padL = 58;
  const padR = 14;
  const padT = 12;
  const padB = 20;
  const plotW = w - padL - padR;
  const plotH = h - padT - padB;
  const n = newRecords.length;

  const xAt = (i: number) => padL + (i / Math.max(n - 1, 1)) * plotW;
  const yAt = (v: number) => padT + (1 - (v - yMin) / Math.max(yMax - yMin, 1e-9)) * plotH;

  const basePath = baseVals
    .map((v, i) => (v !== null ? `${xAt(i).toFixed(1)},${yAt(v).toFixed(1)}` : null))
    .filter(Boolean)
    .join(" ");
  const headPath = headVals
    .map((v, i) => (v !== null ? `${xAt(i).toFixed(1)},${yAt(v).toFixed(1)}` : null))
    .filter(Boolean)
    .join(" ");

  return (
    <div className="records-chart-box">
      <div className="grid-chart-bar">
        <span className="grid-chart-subtitle">
          {humanizeIdentifier(activeCol)} · Base (dashed) vs Head (solid)
        </span>
        {numericChanged.length > 1 && (
          <div className="cad-seg-bar" role="group" aria-label="Chart metric">
            {numericChanged.slice(0, 5).map((col) => (
              <button
                key={col}
                type="button"
                aria-pressed={activeCol === col}
                className={`cad-seg-btn ${activeCol === col ? "is-active" : ""}`}
                onClick={() => setSelectedCol(col)}
              >
                {humanizeIdentifier(col, { compact: true })}
              </button>
            ))}
          </div>
        )}
      </div>
      <svg
        className="records-series-svg"
        viewBox={`0 0 ${w} ${h}`}
        role="img"
        aria-label={`${label} ${activeCol} comparison chart`}
      >
        {[yMax, (yMin + yMax) / 2, yMin].map((tick, idx) => {
          const y = yAt(tick);
          return (
            <g key={idx}>
              <line x1={padL} y1={y} x2={w - padR} y2={y} className="grid-axis-line" />
              <text x={padL - 6} y={y + 3} textAnchor="end" className="grid-axis-text">
                {formatScalar(tick)}
              </text>
            </g>
          );
        })}
        {basePath && <polyline points={basePath} className="grid-line-base grid-series-stroke-0" />}
        {headPath && <polyline points={headPath} className="grid-line-head grid-series-stroke-0 is-emphasized" />}
        {headVals.map((v, i) =>
          v !== null ? (
            <circle key={i} cx={xAt(i)} cy={yAt(v)} r="2.8" className="grid-point-head grid-series-fill-0">
              <title>{`#${i + 1}: Base ${formatScalar(baseVals[i])} → Head ${formatScalar(v)}`}</title>
            </circle>
          ) : null,
        )}
        {Array.from({ length: n }, (_, i) => (
          <text key={i} x={xAt(i)} y={h - 5} textAnchor="middle" className="grid-axis-text">
            #{i + 1}
          </text>
        ))}
      </svg>
    </div>
  );
};

export const VectorSparkline: React.FC<{ values: number[]; label: string }> = ({ values, label }) => {
  if (values.length < 2) return null;
  const min = Math.min(...values);
  const max = Math.max(...values);
  const span = Math.max(max - min, 1e-6);
  const w = 180;
  const h = 56;
  const padX = 10;
  const padY = 10;
  const pts = values
    .map((v, i) => {
      const x = padX + (i / (values.length - 1)) * (w - padX * 2);
      const y = padY + (1 - (v - min) / span) * (h - padY * 2);
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");

  return (
    <svg className="vector-spark-svg" viewBox={`0 0 ${w} ${h}`} role="img" aria-label={`${label} trend`}>
      <polyline points={pts} className="grid-line-head grid-series-stroke-0 is-emphasized" />
      {values.map((v, i) => {
        const x = padX + (i / (values.length - 1)) * (w - padX * 2);
        const y = padY + (1 - (v - min) / span) * (h - padY * 2);
        return (
          <circle key={i} cx={x} cy={y} r="2.4" className="grid-point-head grid-series-fill-0">
            <title>{`#${i + 1}: ${formatScalar(v)}`}</title>
          </circle>
        );
      })}
    </svg>
  );
};

export function hasVisualParameterData(inputs: FileDiff[], outputs: FileDiff[]): boolean {
  const { items, grids } = extractParameterImpact(inputs, outputs);
  return items.length > 0 || grids.length > 0;
}

export type { ParamDiff };
