import React,{ useMemo,useState } from "react";
import type { ParamDiff } from "../../types";
import { GridVisualPanel } from "./ParameterCharts";
import {
formatScalar,
formatSigned,
gridRange,
} from "./ParameterValue";
import {
barFraction,
classify,
formatPair,
formatPct,
gridDelta,isNegligible,tintBucket
} from "./parameterDiff";

import { tintClass } from "./parameterDiff";
import { displayParamLabel, KeyCell, ParamRowFrame, type ParamRowProps } from "./ParameterRowParts";
import { RecordsDiffRow, StructuredDiffRow } from "./ParameterStructuredRows";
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

const GridDiffRow: React.FC<ParamRowProps> = ({
  filePath,
  leaf,
  inGroup,
  diff,
  highlighted,
  onActivateGrid,
  access,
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
      <ParamRowFrame
        diff={diff}
        access={access}
        className={`param-row param-row--expandable ${open ? "is-open" : ""} ${negligible ? "is-negligible" : ""} ${highlighted ? "is-highlighted" : ""}`}
        onActivate={handleToggle}
      >
        <KeyCell diff={diff} access={access} label={label} open={open} onToggle={handleToggle} />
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
      </ParamRowFrame>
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

const VectorDiffRow: React.FC<ParamRowProps> = ({ leaf, inGroup, diff, highlighted, access }) => {
  const oldVec = diff.old_value as number[];
  const newVec = diff.new_value as number[];
  const pairs = oldVec.map((ov, i) => formatPair(ov, newVec[i]));
  const deltas = newVec.map((nv, i) => formatSigned(nv - oldVec[i]));
  const label = displayParamLabel(leaf, inGroup);

  return (
    <ParamRowFrame diff={diff} access={access} className={`param-row ${highlighted ? "is-highlighted" : ""}`}>
      <KeyCell diff={diff} access={access} label={label} />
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
    </ParamRowFrame>
  );
};

const ScalarDiffRow: React.FC<ParamRowProps> = ({ leaf, inGroup, diff, fileMaxAbsPct, highlighted, access }) => {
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
    <ParamRowFrame
      diff={diff}
      access={access}
      className={`param-row ${negligible ? "is-negligible" : ""} ${highlighted ? "is-highlighted" : ""}`}
    >
      <KeyCell diff={diff} access={access} label={label} />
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
    </ParamRowFrame>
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

