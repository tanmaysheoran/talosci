import React,{ useMemo,useState } from "react";
import type { FileDiff } from "../../types";
import {
extractParameterImpact,
GridExplorerCard,ParameterImpactChart,type ImpactItem
} from "./ParameterCharts";
import { filterDiffs, isNegligible, splitFiles } from "./parameterDiff";
import { FileParamGroup } from "./ParameterFileGroup";
import { loadParamOrder, orderFiles, PARAM_ORDERS, saveParamOrder, type OrderedFile, type ParamOrder } from "./parameterOrder";
import { useParameterRows } from "./useParameterRows";
import { fileGroupMenu, type ReviewSide } from "../../core/actions/reviewActions";
import { useCopy } from "../../core/copy";
export { DeltaBar, type DeltaBarProps } from "./ParameterRow";

export interface ParameterDiffSectionProps {
  files: FileDiff[];
  id?: string;
  loading?: boolean;
  onOpenFile?: (filePath: string, side: ReviewSide) => void;
}

export const ParameterDiffSection: React.FC<ParameterDiffSectionProps> = ({
  files,
  id = "review-parameters",
  loading = false,
  onOpenFile,
}) => {
  const copy = useCopy();
  const [order, setOrder] = useState<ParamOrder>(loadParamOrder);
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

  const blocks = [
    { label: "Inputs", entries: orderFiles(inputs, order) },
    { label: "Pipeline outputs", entries: orderFiles(outputs, order) },
  ].filter(({ entries }) => entries.length > 0);
  const ordered: OrderedFile[] = blocks.flatMap(({ entries }) => entries);
  const allVisible = [...inputs, ...outputs];
  const allExpanded = allVisible.length > 0 && allVisible.every((f) => isGroupOpen(f));

  function toggleAll() {
    const nextOpen = !allExpanded;
    const next: Record<string, boolean> = {};
    for (const f of allVisible) next[f.path] = nextOpen;
    setOverrides((prev) => ({ ...prev, ...next }));
  }

  const rows = useParameterRows({
    files: ordered,
    isOpen: isGroupOpen,
    open: (file) => setOverrides((prev) => ({ ...prev, [file.path]: true })),
    onOpenFile,
  });

  function groupMenu(file: FileDiff) {
    const whole = files.find(({ path }) => path === file.path) ?? file;
    return {
      label: file.path,
      items: fileGroupMenu(whole, {
        isOpen: isGroupOpen(file),
        others: allVisible.length - 1,
        filtering: isFiltering,
        toggle: () => toggleGroup(file),
        collapseOthers: () => setOverrides((prev) => ({
          ...prev,
          ...Object.fromEntries(allVisible.map(({ path }) => [path, path === file.path])),
        })),
        copy,
        open: onOpenFile,
      }),
    };
  }

  function changeOrder(next: ParamOrder) {
    saveParamOrder(next);
    setOrder(next);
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
            <label className="param-sort">
              <span>Sort</span>
              <select value={order} onChange={(e) => changeOrder(e.target.value as ParamOrder)}>
                {PARAM_ORDERS.map(({ value, label }) => (
                  <option key={value} value={value}>{label}</option>
                ))}
              </select>
            </label>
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
          <div className="params-tables-pane" ref={rows.container} onFocus={rows.onFocus}>
            {blocks.map((block) => (
              <div key={block.label} className="params-block">
                <div className="params-block-label">{block.label}</div>
                {block.entries.map(({ file, groups }) => (
                  <FileParamGroup
                    key={file.path}
                    file={file}
                    groups={groups}
                    isOpen={isGroupOpen(file)}
                    onToggle={() => toggleGroup(file)}
                    menu={() => groupMenu(file)}
                    access={rows.access}
                    highlightedId={highlightedId}
                    onActivateGrid={setActiveGridId}
                  />
                ))}
              </div>
            ))}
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
