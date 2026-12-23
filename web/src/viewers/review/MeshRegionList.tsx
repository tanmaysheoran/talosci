import type { KeyboardEvent } from "react";
import { sortRegionsBySeverity, type MeshMergeRegion } from "./meshMergeTypes";

interface MeshRegionListProps {
  regions: MeshMergeRegion[];
  total: number;
  selectedId: string | null;
  canWrite: boolean;
  busy: boolean;
  onSelect: (region: MeshMergeRegion) => void;
  onResolve: (regionId: string, choice: "ours" | "theirs" | "base") => void;
}

export function MeshRegionList({
  regions,
  total,
  selectedId,
  canWrite,
  busy,
  onSelect,
  onResolve,
}: MeshRegionListProps) {
  const ordered = sortRegionsBySeverity(regions);

  function handleKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (!ordered.length) return;
    const currentIdx = Math.max(
      0,
      ordered.findIndex((item) => item.region_id === selectedId),
    );
    if (event.key === "ArrowDown") {
      event.preventDefault();
      onSelect(ordered[(currentIdx + 1) % ordered.length]);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      onSelect(ordered[(currentIdx - 1 + ordered.length) % ordered.length]);
    }
  }

  if (ordered.length === 0) {
    return <p className="muted">No disputed or interacting regions recorded for this group.</p>;
  }

  return (
    <div className="mesh-regions-wrap">
      <div className="mesh-regions-head">
        <strong>Regions ({ordered.length} of {total})</strong>
        <span className="muted">Use Up/Down arrows to inspect bounds and affected entities</span>
      </div>
      <div
        className="mesh-region-listbox"
        role="listbox"
        tabIndex={0}
        aria-label="Mesh merge regions"
        onKeyDown={handleKeyDown}
      >
        {ordered.map((reg) => {
          const isSelected = reg.region_id === selectedId;
          const needsDecision = reg.severity === "conflict" || reg.severity === "interacting_review";
          return (
            <div
              key={reg.region_id}
              role="option"
              aria-selected={isSelected}
              className={`mesh-region-row ${isSelected ? "is-selected" : ""}`}
              onClick={() => onSelect(reg)}
            >
              <div className="mesh-region-main">
                <div className="mesh-region-title">
                  <code className="mono">{reg.region_id.slice(0, 12)}</code>
                  <span className={`pill mesh-sev-${reg.severity}`}>{reg.severity.replaceAll("_", " ")}</span>
                  {reg.resolution && <span className="pill">chosen: {reg.resolution}</span>}
                </div>
                <div className="mesh-region-meta">
                  <span>Causes: {reg.causes.join(", ") || "none"}</span>
                  <span>
                    Points: ours {reg.ours_points.length}, theirs {reg.theirs_points.length},
                    divergent {reg.divergent_points.length}, cells {reg.affected_cells.length}
                  </span>
                  {reg.affected_patches.length > 0 && (
                    <span>Patches: {reg.affected_patches.join(", ")}</span>
                  )}
                </div>
              </div>
              {needsDecision && (
                <div className="mesh-region-actions">
                  {(["ours", "theirs", "base"] as const).map((choice) => (
                    <button
                      key={choice}
                      type="button"
                      className="btn btn-sm"
                      disabled={busy || !canWrite}
                      onClick={(event) => {
                        event.stopPropagation();
                        onResolve(reg.region_id, choice);
                      }}
                    >
                      Use {choice}
                    </button>
                  ))}
                </div>
              )}
            </div>
          );
        })}
      </div>
    </div>
  );
}
