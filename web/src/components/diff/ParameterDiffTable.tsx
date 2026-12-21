import React,{ useMemo,useState } from "react";
import { humanizeKeyPath } from "../../core/formatLabel";
import type { FileDiff } from "../../types";
import {
extractParameterImpact,
GridExplorerCard,ParameterImpactChart,type ImpactItem
} from "./ParameterCharts";
import {
filterDiffs,formatPct,groupByPrefix,
isNegligible,
largestPctDiff,
splitFiles
} from "./parameterDiff";

import { ParamRow } from "./ParameterRow";
export { DeltaBar, type DeltaBarProps } from "./ParameterRow";
interface FileGroupProps {
  file: FileDiff;
  isOpen: boolean;
  onToggle: () => void;
  highlightedId: string | null;
  onActivateGrid: (id: string) => void;
}

const FileParamGroup: React.FC<FileGroupProps> = ({
  file,
  isOpen,
  onToggle,
  highlightedId,
  onActivateGrid,
}) => {
  const diffs = file.param_diffs ?? [];
  const groups = useMemo(() => groupByPrefix(diffs), [diffs]);
  const largest = useMemo(() => largestPctDiff(diffs), [diffs]);
  const fileMaxAbsPct = useMemo(() => {
    let max = 0;
    for (const d of diffs) {
      if (typeof d.pct_delta === "number" && Number.isFinite(d.pct_delta)) {
        const abs = Math.abs(d.pct_delta);
        if (abs > max) max = abs;
      }
    }
    return max;
  }, [diffs]);

  return (
    <section className="param-group">
      <button
        type="button"
        className="param-group-head"
        aria-expanded={isOpen}
        onClick={onToggle}
      >
        <span className="param-group-title">
          <span className="param-caret" aria-hidden="true">
            {isOpen ? "▾" : "▸"}
          </span>
          <span className="param-group-path" title={file.path}>
            {file.path}
          </span>
        </span>
        <span className="param-group-meta">
          <small>
            {diffs.length} {diffs.length === 1 ? "change" : "changes"}
          </small>
          {!isOpen && largest && typeof largest.pct_delta === "number" && (
            <small className="param-group-hint">
              · largest {humanizeKeyPath(largest.key_path, { compact: true })} {formatPct(largest.pct_delta)}
            </small>
          )}
        </span>
      </button>

      {isOpen && (
        <div className="param-table-wrap">
          <table className="param-table">
            <thead>
              <tr>
                <th scope="col" className="param-col-key">
                  Parameter
                </th>
                <th scope="col" className="param-col-num param-col-base">
                  Base
                </th>
                <th scope="col" className="param-col-num param-col-head">
                  Head
                </th>
                <th scope="col" className="param-col-num param-col-delta">
                  Δ
                </th>
                <th scope="col" className="param-col-num param-col-pct">
                  Δ%
                </th>
                <th scope="col" className="param-col-bar" aria-label="Magnitude" />
              </tr>
            </thead>
            {groups.map((group, idx) => (
              <tbody key={group.prefix ?? `__root_${idx}`}>
                {group.prefix !== null && (
                  <tr className="param-subhead">
                    <th colSpan={6} scope="colgroup" title={group.prefix}>
                      {humanizeKeyPath(group.prefix)}
                    </th>
                  </tr>
                )}
                {group.rows.map(({ leaf, diff }) => (
                  <ParamRow
                    key={diff.key_path}
                    filePath={file.path}
                    leaf={leaf}
                    inGroup={group.prefix !== null}
                    diff={diff}
                    fileMaxAbsPct={fileMaxAbsPct}
                    highlighted={highlightedId === `${file.path}::${diff.key_path}`}
                    onActivateGrid={onActivateGrid}
                  />
                ))}
              </tbody>
            ))}
          </table>
        </div>
      )}
    </section>
  );
};

export interface ParameterDiffSectionProps {
  files: FileDiff[];
  id?: string;
  loading?: boolean;
}

export const ParameterDiffSection: React.FC<ParameterDiffSectionProps> = ({
  files,
  id = "review-parameters",
  loading = false,
}) => {
  const [query, setQuery] = useState("");
  const [hideNegligible, setHideNegligible] = useState(false);
  const [overrides, setOverrides] = useState<Record<string, boolean>>({});
  const [highlightedId, setHighlightedId] = useState<string | null>(null);
  const [activeGridId, setActiveGridId] = useState<string | null>(null);

  const totalCount = useMemo(
    () => files.reduce((sum, f) => sum + (f.param_diffs?.length ?? 0), 0),
    [files],
  );
  const hasNegligible = useMemo(
    () => files.some((f) => (f.param_diffs ?? []).some((d) => isNegligible(d))),
    [files],
  );

  const filtered = useMemo(
    () => filterDiffs(files, query, hideNegligible),
    [files, query, hideNegligible],
  );
  const shownCount = useMemo(
    () => filtered.reduce((sum, f) => sum + (f.param_diffs?.length ?? 0), 0),
    [filtered],
  );
  const { inputs, outputs } = useMemo(() => splitFiles(filtered), [filtered]);
  const { items: impactItems, grids: gridEntries } = useMemo(
    () => extractParameterImpact(inputs, outputs),
    [inputs, outputs],
  );

  const hasVisuals = impactItems.length > 0 || gridEntries.length > 0;
  const isFiltering = query.trim().length > 0;

  function isGroupOpen(file: FileDiff): boolean {
    if (isFiltering) return true;
    if (file.path in overrides) return overrides[file.path];
    return !file.path.startsWith("build/");
  }

  function toggleGroup(file: FileDiff) {
    const current = isGroupOpen(file);
    setOverrides((prev) => ({ ...prev, [file.path]: !current }));
  }

  function handleSelectImpact(item: ImpactItem) {
    setOverrides((prev) => ({ ...prev, [item.filePath]: true }));
    setHighlightedId(item.id);
    if (item.kind === "grid") {
      setActiveGridId(item.id);
    }
  }

  const allVisible = [...inputs, ...outputs];
  const allExpanded = allVisible.length > 0 && allVisible.every((f) => isGroupOpen(f));

  function toggleAll() {
    const nextOpen = !allExpanded;
    const next: Record<string, boolean> = {};
    for (const f of allVisible) next[f.path] = nextOpen;
    setOverrides((prev) => ({ ...prev, ...next }));
  }

  const countLabel =
    shownCount !== totalCount ? `${shownCount} of ${totalCount}` : String(totalCount);

  return (
    <section
      id={id}
      className={`params-section surface-updatable ${loading ? "is-loading" : ""}`}
      aria-label="Parameter changes"
    >
      <div className="params-header">
        <div className="params-title-group">
          <h2 className="band-title">Parameter changes</h2>
          <span className="params-count">{countLabel}</span>
        </div>
        {totalCount > 0 && (
          <div className="params-controls">
            {totalCount > 8 && (
              <input
                type="search"
                className="param-filter-input"
                value={query}
                onChange={(e) => setQuery(e.target.value)}
                placeholder="Filter parameters…"
                aria-label="Filter parameter keys"
              />
            )}
            {hasNegligible && (
              <label className="param-inline-check">
                <input
                  type="checkbox"
                  checked={hideNegligible}
                  onChange={(e) => setHideNegligible(e.target.checked)}
                />
                <span>Hide negligible (&lt; 0.01%)</span>
              </label>
            )}
            {allVisible.length > 0 && (
              <button type="button" className="btn btn-sm" onClick={toggleAll}>
                {allExpanded ? "Collapse all" : "Expand all"}
              </button>
            )}
          </div>
        )}
      </div>

      {totalCount === 0 ? (
        <div className="params-empty">No YAML or JSON parameter changes.</div>
      ) : allVisible.length === 0 ? (
        <div className="params-empty">No parameters match.</div>
      ) : (
        <div className={`params-workbench ${hasVisuals ? "" : "params-workbench--single"}`}>
          <div className="params-tables-pane">
            {inputs.length > 0 && (
              <div className="params-block">
                <div className="params-block-label">Inputs</div>
                {inputs.map((file) => (
                  <FileParamGroup
                    key={file.path}
                    file={file}
                    isOpen={isGroupOpen(file)}
                    onToggle={() => toggleGroup(file)}
                    highlightedId={highlightedId}
                    onActivateGrid={setActiveGridId}
                  />
                ))}
              </div>
            )}
            {outputs.length > 0 && (
              <div className="params-block">
                <div className="params-block-label">Pipeline outputs</div>
                {outputs.map((file) => (
                  <FileParamGroup
                    key={file.path}
                    file={file}
                    isOpen={isGroupOpen(file)}
                    onToggle={() => toggleGroup(file)}
                    highlightedId={highlightedId}
                    onActivateGrid={setActiveGridId}
                  />
                ))}
              </div>
            )}
          </div>

          {hasVisuals && (
            <aside className="params-visual-pane" aria-label="Parameter change graphs">
              <ParameterImpactChart
                items={impactItems}
                activeId={highlightedId}
                onSelectItem={handleSelectImpact}
              />
              <GridExplorerCard
                grids={gridEntries}
                activeGridId={activeGridId}
                onSelectGrid={(gridId) => {
                  setActiveGridId(gridId);
                  setHighlightedId(gridId);
                }}
              />
            </aside>
          )}
        </div>
      )}
    </section>
  );
};
