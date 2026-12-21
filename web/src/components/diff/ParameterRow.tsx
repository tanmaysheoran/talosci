import React,{ useMemo,useState } from "react";
import { humanizeIdentifier,humanizeKeyPath } from "../../core/formatLabel";
import type { ParamDiff } from "../../types";
import {
GridVisualPanel,RecordsSeriesChart
} from "./ParameterCharts";
import {
formatScalar,
formatSigned,
gridRange,
isStructuredValue,
StructuredBody,
summarizeValue,
} from "./ParameterValue";
import {
barFraction,
classify,
diffRecords,formatPair,
formatPct,
gridDelta,isNegligible,tintBucket
} from "./parameterDiff";

import { tintClass } from "./parameterDiff";
export interface DeltaBarProps {
  value: number;
  maxAbs: number;
  capAt100?: boolean;
  tone?: "neutral" | "good" | "bad";
}

export const DeltaBar: React.FC<DeltaBarProps> = ({
  value,
  maxAbs,
  capAt100 = true,
  tone = "neutral",
}) => {
  const { fraction, clipped } = capAt100
    ? barFraction(value, maxAbs)
    : maxAbs > 0 && Number.isFinite(value)
      ? { fraction: Math.min(Math.abs(value) / maxAbs, 1), clipped: false }
      : { fraction: 0, clipped: false };
  const halfWidth = 44;
  const barW = Math.max(fraction > 0 ? 1.5 : 0, fraction * halfWidth);
  const isPos = value >= 0;
  const x = isPos ? 48 : 48 - barW;

  return (
    <svg
      className={`delta-bar delta-bar--${tone}`}
      viewBox="0 0 96 10"
      width="96"
      height="10"
      aria-hidden="true"
    >
      <line className="delta-bar-axis" x1="48" y1="0" x2="48" y2="10" />
      {barW > 0 && (
        <rect className="delta-bar-fill" x={x} y="2" width={barW} height="6" rx="1" />
      )}
      {clipped && isPos && (
        <polygon className="delta-bar-notch" points="92,2 96,5 92,8" />
      )}
      {clipped && !isPos && (
        <polygon className="delta-bar-notch" points="4,2 0,5 4,8" />
      )}
    </svg>
  );
};

const GridThumbnail: React.FC<{ delta: number[][]; maxAbs: number }> = ({ delta, maxAbs }) => {
  const rows = delta.length;
  const cols = delta[0]?.length ?? 0;
  if (rows === 0 || cols === 0 || rows * cols > 400) return null;

  const cellW = Math.min(14, 96 / cols);
  const cellH = Math.min(6, 18 / rows);
  const width = Math.max(1, cols * cellW);
  const height = Math.max(1, rows * cellH);

  return (
    <svg
      className="param-grid-thumb"
      viewBox={`0 0 ${width} ${height}`}
      width={Math.round(width)}
      height={Math.round(height)}
      aria-hidden="true"
    >
      {delta.map((row, r) =>
        row.map((val, c) => (
          <rect
            key={`${r}-${c}`}
            className={tintClass(tintBucket(val, maxAbs))}
            x={c * cellW}
            y={r * cellH}
            width={Math.max(0.5, cellW - 0.5)}
            height={Math.max(0.5, cellH - 0.5)}
          />
        )),
      )}
    </svg>
  );
};

const ChangeGutter: React.FC<{ change?: ParamDiff["change"] }> = ({ change }) => {
  if (change === "added") {
    return (
      <span className="param-gutter param-gutter--added" aria-label="Added">
        +
      </span>
    );
  }
  if (change === "removed") {
    return (
      <span className="param-gutter param-gutter--removed" aria-label="Removed">
        −
      </span>
    );
  }
  return null;
};

interface ParamRowProps {
  filePath: string;
  leaf: string;
  inGroup: boolean;
  diff: ParamDiff;
  fileMaxAbsPct: number;
  highlighted?: boolean;
  onActivateGrid?: (id: string) => void;
}

function displayParamLabel(leaf: string, inGroup: boolean): string {
  return inGroup ? humanizeIdentifier(leaf) : humanizeKeyPath(leaf);
}

const GridDiffRow: React.FC<ParamRowProps> = ({
  filePath,
  leaf,
  inGroup,
  diff,
  highlighted,
  onActivateGrid,
}) => {
  const [open, setOpen] = useState(false);
  const [gridView, setGridView] = useState<"delta" | "head" | "base">("delta");
  const oldGrid = diff.old_value as number[][];
  const newGrid = diff.new_value as number[][];
  const rows = newGrid.length;
  const cols = newGrid[0].length;
  const { delta, mean, maxAbs } = useMemo(() => gridDelta(oldGrid, newGrid), [oldGrid, newGrid]);
  const negligible = isNegligible(diff);
  const label = displayParamLabel(leaf, inGroup);
  const rowId = `${filePath}::${diff.key_path}`;

  function handleToggle() {
    setOpen((v) => !v);
    onActivateGrid?.(rowId);
  }

  return (
    <>
      <tr
        className={`param-row param-row--expandable ${open ? "is-open" : ""} ${negligible ? "is-negligible" : ""} ${highlighted ? "is-highlighted" : ""}`}
        data-key={diff.key_path}
        onClick={handleToggle}
      >
        <td className="param-col-key">
          <button
            type="button"
            className="param-expand-btn"
            aria-expanded={open}
            onClick={(e) => {
              e.stopPropagation();
              handleToggle();
            }}
          >
            <span className="param-caret" aria-hidden="true">
              {open ? "▾" : "▸"}
            </span>
            <ChangeGutter change={diff.change} />
            <span className="param-key" title={diff.key_path}>
              {label}
            </span>
          </button>
        </td>
        <td className="param-col-summary" colSpan={2}>
          <span className="param-badge">
            {rows} × {cols} grid
          </span>
          <span className="param-structured-range">{gridRange(newGrid)}</span>
        </td>
        <td className="param-col-delta" colSpan={2}>
          <span className="param-delta">mean {formatSigned(mean)}</span>
        </td>
        <td className="param-col-bar">
          <GridThumbnail delta={delta} maxAbs={maxAbs} />
        </td>
      </tr>
      {open && (
        <tr className="param-detail">
          <td colSpan={6}>
            <div className="param-structured-body">
              <GridVisualPanel
                oldGrid={oldGrid}
                newGrid={newGrid}
                label={label}
                keyPath={diff.key_path}
                mode={gridView}
                onModeChange={setGridView}
              />
            </div>
          </td>
        </tr>
      )}
    </>
  );
};

const RecordsDiffRow: React.FC<ParamRowProps> = ({ leaf, inGroup, diff, highlighted }) => {
  const [open, setOpen] = useState(false);
  const [changedOnly, setChangedOnly] = useState(false);
  const oldRecs = diff.old_value as Record<string, unknown>[];
  const newRecs = diff.new_value as Record<string, unknown>[];
  const { columns, changedColumns, cells } = useMemo(
    () => diffRecords(oldRecs, newRecs),
    [oldRecs, newRecs],
  );
  const visibleColumns =
    changedOnly && changedColumns.size > 0
      ? columns.filter((col) => changedColumns.has(col))
      : columns;
  const label = displayParamLabel(leaf, inGroup);

  return (
    <>
      <tr
        className={`param-row param-row--expandable ${open ? "is-open" : ""} ${highlighted ? "is-highlighted" : ""}`}
        data-key={diff.key_path}
        onClick={() => setOpen((v) => !v)}
      >
        <td className="param-col-key">
          <button
            type="button"
            className="param-expand-btn"
            aria-expanded={open}
            onClick={(e) => {
              e.stopPropagation();
              setOpen((v) => !v);
            }}
          >
            <span className="param-caret" aria-hidden="true">
              {open ? "▾" : "▸"}
            </span>
            <ChangeGutter change={diff.change} />
            <span className="param-key" title={diff.key_path}>
              {label}
            </span>
          </button>
        </td>
        <td className="param-col-summary" colSpan={4}>
          <span className="param-badge">
            {newRecs.length} {newRecs.length === 1 ? "record" : "records"}
          </span>
          <span className="param-structured-range">
            {changedColumns.size} of {columns.length} columns changed
          </span>
        </td>
        <td className="param-col-bar" />
      </tr>
      {open && (
        <tr className="param-detail">
          <td colSpan={6}>
            <div className="param-structured-body">
              <RecordsSeriesChart
                oldRecords={oldRecs}
                newRecords={newRecs}
                changedColumns={changedColumns}
                label={label}
              />
              {columns.length > 8 && (
                <div className="param-structured-bar">
                  <label className="param-inline-check">
                    <input
                      type="checkbox"
                      checked={changedOnly}
                      onChange={(e) => setChangedOnly(e.target.checked)}
                    />
                    <span>Changed columns only</span>
                  </label>
                </div>
              )}
              <div className="value-scroll value-scroll--compact">
                <table className="value-grid value-grid--compact value-records" aria-label={`${diff.key_path} records diff`}>
                  <thead>
                    <tr>
                      <th scope="col">#</th>
                      {visibleColumns.map((col) => (
                        <th
                          key={col}
                          scope="col"
                          title={col}
                          data-col={col}
                          className={changedColumns.has(col) ? undefined : "is-unchanged-col"}
                        >
                          {humanizeIdentifier(col, { compact: true })}
                        </th>
                      ))}
                    </tr>
                  </thead>
                  <tbody>
                    {cells.map((rowCells, rIdx) => (
                      <tr key={rIdx}>
                        <th scope="row">#{rIdx + 1}</th>
                        {visibleColumns.map((col) => {
                          const colIdx = columns.indexOf(col);
                          const cell = rowCells[colIdx];
                          const unchangedCol = !changedColumns.has(col);
                          if (cell.changed) {
                            const [baseFmt, headFmt] =
                              typeof cell.old === "number" && typeof cell.new === "number"
                                ? formatPair(cell.old, cell.new)
                                : [formatScalar(cell.old), formatScalar(cell.new)];
                            return (
                              <td
                                key={col}
                                className="is-changed"
                                title={`Base: ${String(cell.old ?? "—")} → Head: ${String(cell.new ?? "—")}`}
                              >
                                <div className="record-cell-head">{headFmt}</div>
                                <div className="record-cell-base">{baseFmt}</div>
                              </td>
                            );
                          }
                          return (
                            <td
                              key={col}
                              className={unchangedCol ? "is-unchanged-col" : undefined}
                              title={cell.new == null ? undefined : String(cell.new)}
                            >
                              {formatScalar(cell.new)}
                            </td>
                          );
                        })}
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            </div>
          </td>
        </tr>
      )}
    </>
  );
};

const StructuredDiffRow: React.FC<ParamRowProps> = ({ leaf, inGroup, diff, highlighted }) => {
  const [open, setOpen] = useState(false);
  const [sideView, setSideView] = useState<"head" | "base">(
    isStructuredValue(diff.new_value) ? "head" : "base",
  );
  const primary = isStructuredValue(diff.new_value)
    ? (diff.new_value as object)
    : (diff.old_value as object);
  const { summary, detail } = summarizeValue(primary);
  const hasBoth = isStructuredValue(diff.old_value) && isStructuredValue(diff.new_value);
  const activeValue = sideView === "head" ? diff.new_value : diff.old_value;
  const label = displayParamLabel(leaf, inGroup);

  return (
    <>
      <tr
        className={`param-row param-row--expandable ${open ? "is-open" : ""} ${highlighted ? "is-highlighted" : ""}`}
        data-key={diff.key_path}
        onClick={() => setOpen((v) => !v)}
      >
        <td className="param-col-key">
          <button
            type="button"
            className="param-expand-btn"
            aria-expanded={open}
            onClick={(e) => {
              e.stopPropagation();
              setOpen((v) => !v);
            }}
          >
            <span className="param-caret" aria-hidden="true">
              {open ? "▾" : "▸"}
            </span>
            <ChangeGutter change={diff.change} />
            <span className="param-key" title={diff.key_path}>
              {label}
            </span>
          </button>
        </td>
        <td className="param-col-summary" colSpan={4}>
          <span className="param-badge">{summary}</span>
          {detail && <span className="param-structured-range">{detail}</span>}
        </td>
        <td className="param-col-bar" />
      </tr>
      {open && (
        <tr className="param-detail">
          <td colSpan={6}>
            <div className="param-structured-body">
              {hasBoth && (
                <div className="param-structured-bar">
                  <div className="cad-seg-bar" role="group" aria-label={`${label} snapshot`}>
                    {(["head", "base"] as const).map((side) => (
                      <button
                        key={side}
                        type="button"
                        aria-pressed={sideView === side}
                        className={`cad-seg-btn ${sideView === side ? "is-active" : ""}`}
                        onClick={() => setSideView(side)}
                      >
                        {side === "head" ? "Head" : "Base"}
                      </button>
                    ))}
                  </div>
                </div>
              )}
              <div className="value-scroll value-scroll--compact">
                {isStructuredValue(activeValue) ? (
                  <StructuredBody value={activeValue as object} label={`${diff.key_path} ${sideView}`} />
                ) : (
                  <span className="scalar-value">{formatScalar(activeValue)}</span>
                )}
              </div>
            </div>
          </td>
        </tr>
      )}
    </>
  );
};

const VectorDiffRow: React.FC<ParamRowProps> = ({ leaf, inGroup, diff, highlighted }) => {
  const oldVec = diff.old_value as number[];
  const newVec = diff.new_value as number[];
  const pairs = oldVec.map((ov, i) => formatPair(ov, newVec[i]));
  const deltas = newVec.map((nv, i) => formatSigned(nv - oldVec[i]));
  const label = displayParamLabel(leaf, inGroup);

  return (
    <tr className={`param-row ${highlighted ? "is-highlighted" : ""}`} data-key={diff.key_path}>
      <td className="param-col-key">
        <ChangeGutter change={diff.change} />
        <span className="param-key" title={diff.key_path}>
          {label}
        </span>
      </td>
      <td className="param-col-num param-col-base" title={`[${oldVec.join(", ")}]`}>
        <span className="param-vec">
          {pairs.map(([baseStr], i) => (
            <span key={i} className="param-vec-el">
              {baseStr}
            </span>
          ))}
        </span>
      </td>
      <td className="param-col-num param-col-head" title={`[${newVec.join(", ")}]`}>
        <span className="param-vec">
          {pairs.map(([, headStr], i) => (
            <span key={i} className="param-vec-el">
              {headStr}
            </span>
          ))}
        </span>
      </td>
      <td className="param-col-num param-col-delta">
        <span className="param-vec">
          {deltas.map((d, i) => (
            <span key={i} className="param-vec-el">
              {d}
            </span>
          ))}
        </span>
      </td>
      <td className="param-col-num param-col-pct" />
      <td className="param-col-bar" />
    </tr>
  );
};

const ScalarDiffRow: React.FC<ParamRowProps> = ({ leaf, inGroup, diff, fileMaxAbsPct, highlighted }) => {
  const isAdded = diff.change === "added";
  const isRemoved = diff.change === "removed";
  const bothNumeric =
    !isAdded &&
    !isRemoved &&
    typeof diff.old_value === "number" &&
    typeof diff.new_value === "number";

  let baseText = "";
  let headText = "";
  if (bothNumeric) {
    [baseText, headText] = formatPair(diff.old_value as number, diff.new_value as number);
  } else {
    baseText = isAdded ? "" : formatScalar(diff.old_value);
    headText = isRemoved ? "" : formatScalar(diff.new_value);
  }

  const numericDelta =
    diff.numeric_delta != null
      ? diff.numeric_delta
      : bothNumeric
        ? (diff.new_value as number) - (diff.old_value as number)
        : null;
  const pct = typeof diff.pct_delta === "number" && Number.isFinite(diff.pct_delta) ? diff.pct_delta : null;
  const pctText = pct !== null ? formatPct(pct) : "";
  const negligible = isNegligible(diff);
  const label = displayParamLabel(leaf, inGroup);

  return (
    <tr
      className={`param-row ${negligible ? "is-negligible" : ""} ${highlighted ? "is-highlighted" : ""}`}
      data-key={diff.key_path}
    >
      <td className="param-col-key">
        <ChangeGutter change={diff.change} />
        <span className="param-key" title={diff.key_path}>
          {label}
        </span>
      </td>
      <td
        className={bothNumeric ? "param-col-num param-col-base" : "param-col-text param-col-base"}
        title={isAdded || diff.old_value == null ? undefined : String(diff.old_value)}
      >
        {baseText}
      </td>
      <td
        className={bothNumeric ? "param-col-num param-col-head" : "param-col-text param-col-head"}
        title={isRemoved || diff.new_value == null ? undefined : String(diff.new_value)}
      >
        {headText}
      </td>
      <td className="param-col-num param-col-delta">
        {numericDelta !== null ? formatSigned(numericDelta) : ""}
        {pctText && <span className="param-pct-inline"> ({pctText})</span>}
      </td>
      <td className="param-col-num param-col-pct">{pctText}</td>
      <td className="param-col-bar">
        {pct !== null && <DeltaBar value={pct} maxAbs={fileMaxAbsPct} />}
      </td>
    </tr>
  );
};

export const ParamRow: React.FC<ParamRowProps> = (props) => {
  const kind = classify(props.diff);
  switch (kind) {
    case "grid":
      return <GridDiffRow {...props} />;
    case "records":
      return <RecordsDiffRow {...props} />;
    case "structured":
      return <StructuredDiffRow {...props} />;
    case "vector":
      return <VectorDiffRow {...props} />;
    default:
      return <ScalarDiffRow {...props} />;
  }
};

