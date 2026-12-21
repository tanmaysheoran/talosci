import React,{ useMemo,useState } from "react";
import { humanizeFileTag,humanizeIdentifier,humanizeKeyPath } from "../../core/formatLabel";
import type { FileDiff,ParamDiff } from "../../types";
import { barFraction,classify,formatPair,formatPct } from "./parameterDiff";
import { formatScalar,formatSigned } from "./ParameterValue";
export * from "./GridCharts";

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

  const disambiguate = <T extends { filePath: string }>(
    list: T[],
    get: (item: T) => string,
    set: (item: T, value: string) => void,
    format: (label: string, tag: string) => string,
  ) => {
    const counts = new Map<string, number>();
    for (const item of list) counts.set(get(item), (counts.get(get(item)) ?? 0) + 1);
    for (const item of list) {
      const key = get(item);
      if ((counts.get(key) ?? 0) > 1) set(item, format(key, humanizeFileTag(item.filePath)));
    }
  };
  disambiguate(grids, (g) => g.shortLabel, (g, v) => { g.shortLabel = v; }, (l, t) => `${l} (${t})`);
  disambiguate(items, (i) => i.label, (i, v) => { i.label = v; }, (l, t) => `${l} · ${t}`);

  items.sort((a, b) => {
    if (a.section !== b.section) return a.section === "input" ? -1 : 1;
    return Math.abs(b.pct) - Math.abs(a.pct);
  });

  return { items, grids };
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
