import React, { useMemo, useState } from "react";
import { humanizeIdentifier } from "../../core/formatLabel";
import { RecordsSeriesChart } from "./ParameterCharts";
import { formatScalar, isStructuredValue, StructuredBody, summarizeValue } from "./ParameterValue";
import { diffRecords, formatPair } from "./parameterDiff";
import { displayParamLabel, KeyCell, ParamRowFrame, type ParamRowProps } from "./ParameterRowParts";

export const RecordsDiffRow: React.FC<ParamRowProps> = ({ leaf, inGroup, diff, highlighted, access }) => {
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
      <ParamRowFrame
        diff={diff}
        access={access}
        className={`param-row param-row--expandable ${open ? "is-open" : ""} ${highlighted ? "is-highlighted" : ""}`}
        onActivate={() => setOpen((v) => !v)}
      >
        <KeyCell diff={diff} access={access} label={label} open={open} onToggle={() => setOpen((v) => !v)} />
        <td className="param-col-summary" colSpan={4}>
          <span className="param-badge">
            {newRecs.length} {newRecs.length === 1 ? "record" : "records"}
          </span>
          <span className="param-structured-range">
            {changedColumns.size} of {columns.length} columns changed
          </span>
        </td>
        <td className="param-col-bar" />
      </ParamRowFrame>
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

export const StructuredDiffRow: React.FC<ParamRowProps> = ({ leaf, inGroup, diff, highlighted, access }) => {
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
      <ParamRowFrame
        diff={diff}
        access={access}
        className={`param-row param-row--expandable ${open ? "is-open" : ""} ${highlighted ? "is-highlighted" : ""}`}
        onActivate={() => setOpen((v) => !v)}
      >
        <KeyCell diff={diff} access={access} label={label} open={open} onToggle={() => setOpen((v) => !v)} />
        <td className="param-col-summary" colSpan={4}>
          <span className="param-badge">{summary}</span>
          {detail && <span className="param-structured-range">{detail}</span>}
        </td>
        <td className="param-col-bar" />
      </ParamRowFrame>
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
