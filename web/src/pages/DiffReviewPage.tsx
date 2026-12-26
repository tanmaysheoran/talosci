import React, { useEffect, useState } from "react";
import { useNavigate } from "react-router";
import { blobPath } from "../app/paths";
import { usePlugin, useReportFormats } from "../app/PluginsContext";
import type { ApiClient } from "../core/api";
import { useMeshPair } from "../core/useMeshPair";
import { ParameterDiffSection } from "../components/diff/ParameterDiffTable";
import { ReportModal, type ReportFormat } from "../components/diff/ReportModal";
import { PluginBoundary } from "../components/ui/PluginBoundary";
import { ResizeHandle } from "../components/ui/ResizeHandle";
import { Viewport3D } from "../components/cad/Viewport3D";
import type { ThemeSpec } from "../themes";
import type { EnrichedDiffPayload } from "../types";
import { InspectorRail, type RailTab } from "./review/InspectorRail";
import { ReviewSummary } from "./review/ReviewSummary";

interface DiffReviewPageProps {
  client: ApiClient;
  repo: string;
  diff: EnrichedDiffPayload | null;
  baseRef: string;
  headRef: string;
  loading: boolean;
  theme: ThemeSpec;
  onFloatReport?: (format: ReportFormat) => void;
  onOpenModels?: (meshPath: string) => void;
}

const DEFAULT_RAIL_W = 360;
const DEFAULT_STUDIO_H = 520;

function readSavedNum(key: string, fallback: number, min: number, max: number): number {
  try {
    const raw = window.localStorage.getItem(key);
    if (raw) {
      const v = Number(raw);
      if (Number.isFinite(v)) return Math.max(min, Math.min(max, v));
    }
  } catch {
  }
  return fallback;
}

function scrollToSection(id: string) {
  const el = document.getElementById(id);
  if (!el) return;
  const reduced =
    typeof window !== "undefined" &&
    typeof window.matchMedia === "function" &&
    window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  el.scrollIntoView({ block: "start", behavior: reduced ? "auto" : "smooth" });
}

export const DiffReviewPage: React.FC<DiffReviewPageProps> = ({
  client,
  repo,
  diff,
  baseRef,
  headRef,
  loading,
  theme,
  onFloatReport,
  onOpenModels,
}) => {
  const { CircuitsBand } = usePlugin("lapsim");
  const navigate = useNavigate();
  const reportFormats = useReportFormats(client);
  const [meshChoice, setMeshChoice] = useState("");
  const [circuitChoice, setCircuitChoice] = useState("");
  const [railTab, setRailTab] = useState<RailTab>("gates");
  const [reportFormat, setReportFormat] = useState<ReportFormat | null>(null);

  const [railWidth, setRailWidth] = useState<number>(() =>
    readSavedNum("talos-rail-w", DEFAULT_RAIL_W, 290, 720),
  );
  const [studioHeight, setStudioHeight] = useState<number>(() =>
    readSavedNum("talos-studio-h", DEFAULT_STUDIO_H, 380, 920),
  );
  const [expanded, setExpanded] = useState(false);

  useEffect(() => {
    try {
      window.localStorage.setItem("talos-rail-w", String(Math.round(railWidth)));
      window.localStorage.setItem("talos-studio-h", String(Math.round(studioHeight)));
    } catch {
    }
  }, [railWidth, studioHeight]);

  const selectedMeshPath = diff?.mesh_paths.includes(meshChoice)
    ? meshChoice
    : diff?.mesh_paths[0] ?? "";
  const selectedCircuit = diff?.circuits?.some(({ circuit }) => circuit === circuitChoice)
    ? circuitChoice
    : diff?.circuits?.[0]?.circuit ?? "";
  const baseId = diff?.base_snapshot.id ?? baseRef;
  const headId = diff?.head_snapshot.id ?? headRef;
  const { baseMesh, headMesh, loading: meshLoading, viewKey, control, error, reload } = useMeshPair(
    client,
    repo,
    baseId,
    headId,
    selectedMeshPath,
  );
  const activeMeshDiff =
    diff?.files.find((file) => file.path === selectedMeshPath)?.mesh_diff ?? null;

  const effectiveStudioHeight = expanded ? Math.max(studioHeight, 780) : studioHeight;

  if (!diff && loading) {
    return (
      <div className="workbench-root">
        <div className="review-summary review-summary--skeleton">
          <div className="review-summary-top">
            <div className="review-summary-info">
              <span className="skeleton skeleton-title" />
              <span className="skeleton skeleton-sub" />
            </div>
          </div>
          <div className="kpi-strip kpi-strip--skeleton">
            {Array.from({ length: 6 }).map((_, i) => (
              <div key={i} className="metric-cell">
                <span className="skeleton skeleton-kpi" />
              </div>
            ))}
          </div>
        </div>
        <section className="studio-split studio-split--skeleton">
          <div className="cad-viewport cad-viewport--loading">
            <span className="cad-loading-pill">
              <span className="spinner" />
              Computing 3D surface diff &amp; telemetry…
            </span>
          </div>
          <div className="splitter splitter-v" />
          <aside className="inspector-rail inspector-rail--skeleton">
            <span className="skeleton skeleton-line-full" />
            <span className="skeleton skeleton-line-80" />
            <span className="skeleton skeleton-line-88" />
          </aside>
        </section>
      </div>
    );
  }

  if (!diff) {
    return (
      <div className="page-container review-empty-note">
        Select base and head snapshots to inspect 3D geometry, parameters, and gates.
      </div>
    );
  }

  const paramCount = diff.files.reduce(
    (count, file) => count + (file.param_diffs?.length ?? 0),
    0,
  );
  const geomHead = diff.geometry_check?.head ?? null;
  const activeTrace = selectedCircuit ? diff.traces?.[selectedCircuit] ?? [] : [];

  function handleJump(target: "params" | "gates" | "meshes" | "circuits") {
    if (target === "params") {
      scrollToSection("review-parameters");
    } else if (target === "circuits") {
      scrollToSection("review-circuits");
    } else if (target === "gates") {
      setRailTab("gates");
      scrollToSection("review-studio");
    } else {
      scrollToSection("review-studio");
    }
  }

  return (
    <div className="workbench-root">
      <ReviewSummary
        diff={diff}
        activeMeshDiff={activeMeshDiff}
        paramCount={paramCount}
        reportFormats={reportFormats}
        loading={loading}
        onOpenReport={setReportFormat}
        onJump={handleJump}
      />

      <section
        id="review-studio"
        className="studio-split"
        style={{ height: effectiveStudioHeight }}
      >
        <Viewport3D
          baseMesh={baseMesh}
          headMesh={headMesh}
          meshDiff={activeMeshDiff}
          geometryCheck={geomHead}
          meshPath={selectedMeshPath}
          meshPaths={diff.mesh_paths}
          selectMesh={setMeshChoice}
          baseLabel={baseRef}
          headLabel={headRef}
          loading={meshLoading || loading}
          expanded={expanded}
          onToggleExpand={() => setExpanded((v) => !v)}
          onOpenCompare={
            onOpenModels && selectedMeshPath
              ? () => onOpenModels(selectedMeshPath)
              : undefined
          }
          theme={theme}
          viewKey={viewKey}
          preview={control}
          loadError={error}
          onRetryLoad={reload}
        />

        <ResizeHandle
          orientation="vertical"
          ariaLabel="Resize 3D viewport and inspector rail"
          onDragDelta={(delta) =>
            setRailWidth((w) => Math.max(290, Math.min(720, w - delta)))
          }
          onDoubleClickReset={() => setRailWidth(DEFAULT_RAIL_W)}
        />

        <aside
          className={`inspector-rail surface-updatable ${loading ? "is-loading" : ""}`}
          style={{ width: railWidth }}
          aria-label="Diff Inspector"
        >
          <InspectorRail
            railTab={railTab}
            onSelectTab={setRailTab}
            gates={diff.gates}
            geometryCheck={geomHead}
            activeMeshDiff={activeMeshDiff}
          />
        </aside>
      </section>

      <ResizeHandle
        orientation="horizontal"
        ariaLabel="Resize 3D studio height"
        onDragDelta={(delta) => {
          setExpanded(false);
          setStudioHeight((h) => Math.max(380, Math.min(920, h + delta)));
        }}
        onDoubleClickReset={() => {
          setExpanded(false);
          setStudioHeight(DEFAULT_STUDIO_H);
        }}
      />

      {diff.files.filter(file => file.patch).map(file => (
        <details className="section-panel pr-card-pad" key={file.path}>
          <summary>Text changes · {file.path}</summary>
          <pre className="table-scroll mono">{file.patch}</pre>
        </details>
      ))}
      <ParameterDiffSection
        id="review-parameters"
        files={diff.files}
        loading={loading}
        onOpenFile={client.demoRefs
          ? undefined
          : (path, side) => void navigate(blobPath(repo, side === "base" ? baseId : headId, path))}
      />

      {CircuitsBand && (
        <PluginBoundary name="lap simulation">
          <CircuitsBand
            id="review-circuits"
            circuits={diff.circuits ?? []}
            weightedLap={diff.weighted_lap_time_s ?? null}
            selectedCircuit={selectedCircuit}
            onSelectCircuit={setCircuitChoice}
            activeTrace={activeTrace}
            loading={loading}
          />
        </PluginBoundary>
      )}

      {reportFormat && (
        <ReportModal
          client={client}
          repo={repo}
          baseRef={baseRef}
          headRef={headRef}
          initialFormat={reportFormat}
          onFloat={onFloatReport}
          onClose={() => setReportFormat(null)}
        />
      )}
    </div>
  );
};
