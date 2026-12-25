import React from "react";
import { useSearchParams } from "react-router";
import type { ApiClient } from "../core/api";
import { useMeshPair } from "../core/useMeshPair";
import {
  ModelCompareViewport,
  type ModelCompareMode,
} from "../components/cad/ModelCompareViewport";
import { EmptyState } from "../components/ui/StatusMessage";
import type { ThemeSpec } from "../themes";
import type { EnrichedDiffPayload, MeshGeomDiff } from "../types";

export interface ModelComparePageProps {
  client: ApiClient;
  repo: string;
  diff: EnrichedDiffPayload | null;
  loading: boolean;
  baseRef: string;
  headRef: string;
  theme: ThemeSpec;
}

const VALID_MODES = new Set<ModelCompareMode>(["side", "swipe", "onion", "diff"]);

function splitPath(path: string): { name: string; dir: string } {
  const idx = path.lastIndexOf("/");
  if (idx === -1) return { name: path, dir: "" };
  return { name: path.slice(idx + 1), dir: path.slice(0, idx) };
}

function fmtSignedPct(v: number | null): string {
  if (v === null || !Number.isFinite(v)) return "";
  return ` (${v >= 0 ? "+" : ""}${v.toFixed(2)}%)`;
}

const MeshStatsStrip: React.FC<{ meshDiff: MeshGeomDiff }> = ({ meshDiff }) => {
  const bboxStr = meshDiff.bbox_delta_mm
    .map((v, i) => `${["X", "Y", "Z"][i]} ${v >= 0 ? "+" : ""}${v.toFixed(1)}`)
    .join(" ");

  return (
    <div className="model-stats-strip" aria-label="Geometry diff statistics">
      <div className="model-stat-cell">
        <span className="model-stat-label">Triangles</span>
        <span className="model-stat-value">
          {meshDiff.triangle_count_a.toLocaleString()} →{" "}
          {meshDiff.triangle_count_b.toLocaleString()}
        </span>
        <span className="model-stat-sub">
          +{meshDiff.added_triangles.toLocaleString()} / −
          {meshDiff.removed_triangles.toLocaleString()}
        </span>
      </div>
      <div className="model-stat-cell">
        <span className="model-stat-label">Volume</span>
        <span className="model-stat-value">
          {meshDiff.volume_a_cm3.toFixed(1)} → {meshDiff.volume_b_cm3.toFixed(1)} cm³
        </span>
        <span className="model-stat-sub">
          {meshDiff.volume_delta_pct !== null
            ? `${meshDiff.volume_delta_pct >= 0 ? "+" : ""}${meshDiff.volume_delta_pct.toFixed(2)}%`
            : "—"}
        </span>
      </div>
      <div className="model-stat-cell">
        <span className="model-stat-label">Frontal area</span>
        <span className="model-stat-value">
          {meshDiff.frontal_area_a_m2.toFixed(4)} → {meshDiff.frontal_area_b_m2.toFixed(4)} m²
        </span>
        <span className="model-stat-sub">
          {fmtSignedPct(meshDiff.frontal_area_delta_pct).trim() || "—"}
        </span>
      </div>
      <div className="model-stat-cell">
        <span className="model-stat-label">Bounding box Δ</span>
        <span className="model-stat-value">{bboxStr} mm</span>
        <span className="model-stat-sub">
          Watertight{" "}
          <span className={meshDiff.watertight_regression ? "delta-bad" : undefined}>
            {meshDiff.watertight_a ? "✓" : "✕"} → {meshDiff.watertight_b ? "✓" : "✕"}
          </span>
        </span>
      </div>
      <div className="model-stat-cell">
        <span className="model-stat-label">Deviation</span>
        <span className="model-stat-value">
          max {meshDiff.max_dev_mm.toFixed(2)} mm
        </span>
        <span className="model-stat-sub">
          p95 {meshDiff.p95_dev_mm.toFixed(2)} · mean {meshDiff.mean_dev_mm.toFixed(2)} mm
        </span>
      </div>
      <div className="model-stat-cell">
        <span className="model-stat-label">Cells reused</span>
        <span className="model-stat-value">
          {meshDiff.cells_reused}/{meshDiff.cells_total_b}
        </span>
        <span className="model-stat-sub">
          {(meshDiff.cell_reuse_ratio * 100).toFixed(1)}%
        </span>
      </div>
    </div>
  );
};

export const ModelComparePage: React.FC<ModelComparePageProps> = ({
  client,
  repo,
  diff,
  loading,
  baseRef,
  headRef,
  theme,
}) => {
  const [searchParams, setSearchParams] = useSearchParams();

  const rawMode = searchParams.get("mode") as ModelCompareMode | null;
  const mode: ModelCompareMode =
    rawMode && VALID_MODES.has(rawMode) ? rawMode : "side";

  const meshPaths = diff?.mesh_paths ?? [];
  const rawMesh = searchParams.get("mesh") ?? "";
  const selectedMeshPath = meshPaths.includes(rawMesh) ? rawMesh : meshPaths[0] ?? "";

  const baseId = diff?.base_snapshot.id ?? baseRef;
  const headId = diff?.head_snapshot.id ?? headRef;
  const { baseMesh, headMesh, loading: meshLoading, viewKey, control, error, reload } = useMeshPair(
    client,
    repo,
    baseId,
    headId,
    selectedMeshPath,
  );

  const activeFile = diff?.files.find((f) => f.path === selectedMeshPath) ?? null;
  const activeMeshDiff = activeFile?.mesh_diff ?? null;

  function updateParam(key: "mesh" | "mode", value: string) {
    const next = new URLSearchParams(searchParams);
    next.set("view", "models");
    next.set(key, value);
    setSearchParams(next, { replace: true });
  }

  if (!diff && loading) {
    return (
      <div className="model-compare-layout">
        <div className="model-compare-main">
          <div className="mc-viewport mc-viewport--empty">
            <span className="cad-loading-pill">
              <span className="spinner" />
              Computing 3D surface diff…
            </span>
          </div>
        </div>
      </div>
    );
  }

  if (!diff || meshPaths.length === 0) {
    return (
      <div className="page-container">
        <EmptyState
          title="No mesh files changed"
          description="No mesh files changed between these revisions."
        />
      </div>
    );
  }

  const showSidebar = meshPaths.length > 1;

  return (
    <div className="model-compare-layout">
      {showSidebar && (
        <div className="model-compare-mobile-select">
          <select
            className="ref-select form-select"
            aria-label="Mesh file"
            value={selectedMeshPath}
            onChange={(e) => updateParam("mesh", e.target.value)}
          >
            {meshPaths.map((p) => (
              <option key={p} value={p}>
                {p}
              </option>
            ))}
          </select>
        </div>
      )}

      <div className="model-compare-main">
        {showSidebar && (
          <aside className="model-compare-sidebar" aria-label="Changed meshes">
            <div className="model-compare-sidebar-head">Meshes ({meshPaths.length})</div>
            {meshPaths.map((path) => {
              const file = diff.files.find((f) => f.path === path);
              const md = file?.mesh_diff ?? null;
              const { name, dir } = splitPath(path);
              const isSelected = path === selectedMeshPath;
              return (
                <button
                  key={path}
                  type="button"
                  className={`model-compare-mesh-item ${isSelected ? "is-selected" : ""}`}
                  aria-current={isSelected ? "true" : undefined}
                  onClick={() => updateParam("mesh", path)}
                >
                  <span className="model-compare-mesh-name" title={path}>
                    {name}
                  </span>
                  {dir && <span className="model-compare-mesh-dir">{dir}</span>}
                  <span className="model-compare-mesh-meta">
                    <span>{file?.status ?? "modified"}</span>
                    <span>
                      {md
                        ? md.geometry_identical
                          ? "identical"
                          : `${md.max_dev_mm.toFixed(1)} mm`
                        : "—"}
                    </span>
                  </span>
                </button>
              );
            })}
          </aside>
        )}

        <div className="model-compare-viewport-wrap">
          <ModelCompareViewport
            baseMesh={baseMesh}
            headMesh={headMesh}
            meshDiff={activeMeshDiff}
            meshPath={!showSidebar ? selectedMeshPath : undefined}
            mode={mode}
            onModeChange={(nextMode) => updateParam("mode", nextMode)}
            baseLabel={baseRef}
            headLabel={headRef}
            loading={meshLoading || loading}
            theme={theme}
            viewKey={viewKey}
            preview={control}
            loadError={error}
            onRetryLoad={reload}
          />
        </div>
      </div>

      {activeMeshDiff && <MeshStatsStrip meshDiff={activeMeshDiff} />}
    </div>
  );
};
