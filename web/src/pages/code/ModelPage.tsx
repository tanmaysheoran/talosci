import React, { useCallback, useMemo, useState } from "react";
import { Link, useNavigate } from "react-router";
import { STLLoader } from "three/examples/jsm/loaders/STLLoader.js";
import { blobPath, comparePath } from "../../app/paths";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { useTheme } from "../../app/ThemeContext";
import { Icon } from "../../components/ui/Icon";
import { ErrorState, LoadingState } from "../../components/ui/StatusMessage";
import { Viewport3D } from "../../components/cad/Viewport3D";
import { useResource } from "../../core/useResource";
import type { GeometryCheckReport, PreviewMeshData } from "../../types";
import { CfdStudyDialog } from "./CfdStudyDialog";

export interface CadPartSummary {
  id: string;
  name: string;
  stl_file: string;
  triangle_count: number;
  vertex_count: number;
  watertight: boolean;
  bbox_min_mm: [number, number, number];
  bbox_max_mm: [number, number, number];
  surface_area_mm2: number;
}

export interface ModelAnalysis {
  rev: string;
  path: string;
  artifact_id: string;
  cad_format?: "stl" | "step" | "iges";
  tessellation_quality?: "draft" | "standard" | "fine" | null;
  parts?: CadPartSummary[] | null;
  missing_reason:
    | "ascii_stl"
    | "too_large"
    | "unsupported_format"
    | "step_backend_missing"
    | "step_tessellation_failed"
    | null;
  mesh: {
    triangle_count: number;
    vertex_count: number;
    watertight: boolean;
    bbox_min_mm: [number, number, number];
    bbox_max_mm: [number, number, number];
    surface_area_mm2: number;
    volume_cm3: number;
    frontal_area_m2: number;
    degenerate_count: number;
    duplicate_count: number;
    non_finite_count: number;
  } | null;
  dimensions: {
    chord_mm: number;
    span_mm: number;
    height_mm: number;
  } | null;
  storage: {
    size_bytes: number;
    content_hash: string | null;
    encoding: string | null;
    fallback_reason: string | null;
    compression_ratio: number | null;
  };
  unit_hint: "meters" | "inches" | null;
  regulation_profile: string;
  legality: {
    known: boolean;
    regulation_profile: string;
    legality_box_mm: {
      x: [number, number];
      y: [number, number];
      z: [number, number];
    } | null;
    keepout_boxes_mm?: Array<{
      name: string;
      x: [number, number];
      y: [number, number];
      z: [number, number];
    }>;
    margins_mm: Record<"x" | "y" | "z", { min_margin_mm: number; max_margin_mm: number }> | null;
    violations: string[];
    compliant: boolean | null;
  } | null;
  cfd: {
    ready: boolean;
    blockers: string[];
    warnings: string[];
  };
}

function fmtBytes(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export const ModelPage: React.FC<{
  rev: string;
  path: string;
  onRunCfd?: (analysis: ModelAnalysis) => void;
}> = ({ rev, path, onRunCfd }) => {
  const { client, session, staticDemo } = useSession();
  const { repo, status, branches, defaultBase, canWrite, version, refresh } = useRepo();
  const { theme } = useTheme();
  const navigate = useNavigate();

  const [expanded, setExpanded] = useState(false);
  const [normalizing, setNormalizing] = useState(false);
  const [exportingStl, setExportingStl] = useState(false);
  const [normError, setNormError] = useState("");
  const [normNotice, setNormNotice] = useState("");
  const [cfdOpen, setCfdOpen] = useState(false);
  const [quality, setQuality] = useState<"draft" | "standard" | "fine">("standard");
  const [selectedPart, setSelectedPart] = useState<string>("");

  const isStep = /\.(step|stp|iges|igs)$/i.test(path);

  const loadAnalysis = useCallback(async () => {
    if (!client.repoData) throw new Error("Model analysis is unavailable in this mode.");
    const query: Record<string, string> = { rev, path };
    if (isStep) query.quality = quality;
    return client.repoData<ModelAnalysis>(repo, "models/analysis", query);
  }, [client, repo, rev, path, version, isStep, quality]);

  const analysisRes = useResource(loadAnalysis, `model:${repo}:${rev}:${path}:${quality}`);
  const analysis = analysisRes.data;

  const loadMesh = useCallback(async (): Promise<PreviewMeshData | null> => {
    const extra: Record<string, string> = {};
    if (isStep) {
      extra.quality = quality;
      if (selectedPart) extra.part = selectedPart;
    }
    const preview = await client.meshPreview(
      repo,
      rev,
      path,
      undefined,
      Object.keys(extra).length > 0 ? extra : undefined,
    );
    if (preview) return preview;
    if (isStep) return null;
    const file = await client.file(repo, rev, path);
    const geometry = new STLLoader().parse(await file.data.arrayBuffer());
    try {
      const vertices = geometry.getAttribute("position").count;
      geometry.computeBoundingBox();
      return {
        positions: Array.from(geometry.getAttribute("position").array),
        normals: Array.from(geometry.getAttribute("normal").array),
        indices: Array.from({ length: vertices }, (_, i) => i),
        vertex_count: vertices,
        preview_triangle_count: Math.floor(vertices / 3),
        original_triangle_count: Math.floor(vertices / 3),
        decimated: false,
        bbox_min: geometry.boundingBox!.min.toArray() as [number, number, number],
        bbox_max: geometry.boundingBox!.max.toArray() as [number, number, number],
      };
    } finally {
      geometry.dispose();
    }
  }, [client, repo, rev, path, version, isStep, quality, selectedPart]);

  const meshRes = useResource(loadMesh, `mesh:${repo}:${rev}:${path}:${quality}:${selectedPart}`);

  const geometryCheck = useMemo<GeometryCheckReport | null>(() => {
    if (!analysis?.legality?.known || !analysis.legality.legality_box_mm) return null;
    return {
      regulation_profile: analysis.legality.regulation_profile,
      legality_box_mm: analysis.legality.legality_box_mm,
      keepout_boxes_mm: analysis.legality.keepout_boxes_mm,
      violations: analysis.legality.violations,
      semantic_meta: analysis.mesh
        ? {
            bbox_min_mm: analysis.mesh.bbox_min_mm,
            bbox_max_mm: analysis.mesh.bbox_max_mm,
            watertight: analysis.mesh.watertight,
            triangle_count: analysis.mesh.triangle_count,
            frontal_area_m2: analysis.mesh.frontal_area_m2,
          }
        : undefined,
    };
  }, [analysis]);

  const matchingBranch = useMemo(() => {
    if (!analysis?.rev) return null;
    const direct = branches.find((b) => b.name === rev && b.target === analysis.rev);
    if (direct) return direct.name;
    const current = branches.find((b) => b.is_current && b.target === analysis.rev);
    if (current) return current.name;
    return branches.find((b) => b.target === analysis.rev)?.name ?? null;
  }, [branches, rev, analysis?.rev]);

  const canNormalize = Boolean(canWrite && !staticDemo && client.mutate && matchingBranch && analysis?.rev);

  async function handleNormalize(opts: { convert_ascii: boolean; units: "mm" | "cm" | "m" | "in" }) {
    if (!canNormalize || !client.mutate || !analysis || !matchingBranch || normalizing) return;
    setNormalizing(true);
    setNormError("");
    setNormNotice("");
    try {
      const res = await client.mutate<{ snapshot_id: string; branch: string }>(
        repo,
        "models/normalize",
        {
          branch: matchingBranch,
          parent: analysis.rev,
          path,
          convert_ascii: opts.convert_ascii,
          units: opts.units,
        },
      );
      setNormNotice(`Normalized and committed as ${res.snapshot_id.slice(0, 10)}.`);
      refresh();
      void navigate(blobPath(repo, matchingBranch, path), { replace: true });
    } catch (err) {
      setNormError(err instanceof Error ? err.message : String(err));
    } finally {
      setNormalizing(false);
    }
  }

  async function handleExportStl() {
    if (!canNormalize || !client.mutate || !analysis || !matchingBranch || exportingStl) return;
    setExportingStl(true);
    setNormError("");
    setNormNotice("");
    try {
      const res = await client.mutate<{ snapshot_id: string; branch: string; path: string }>(
        repo,
        "models/export-stl",
        {
          branch: matchingBranch,
          parent: analysis.rev,
          path,
          quality,
        },
      );
      setNormNotice(`Exported companion binary STL to ${res.path} (${res.snapshot_id.slice(0, 10)}).`);
      refresh();
    } catch (err) {
      setNormError(err instanceof Error ? err.message : String(err));
    } finally {
      setExportingStl(false);
    }
  }

  const dockerCap = session?.capabilities?.docker;
  const workersCap = session?.capabilities?.workers;
  const dockerReady = Boolean(
    (dockerCap?.enabled && dockerCap?.available) ||
      (workersCap && (workersCap.docker_online > 0 || workersCap.mode === "remote")),
  );
  const cfdEnabled = Boolean(canWrite && !staticDemo && analysis?.cfd.ready && dockerReady);
  const cfdReason = !analysis?.cfd.ready
    ? analysis?.cfd.blockers[0] || "Model is not ready for CFD."
    : !dockerReady
      ? dockerCap?.reason || "Docker CFD workers are disabled (--allow-docker-workers)."
      : undefined;

  const downloadHref = client.fileUrl ? client.fileUrl(repo, rev, path) : undefined;
  const compareHref = comparePath(repo, defaultBase || rev, rev);

  return (
    <div className="model-page">
      {analysisRes.error && (
        <ErrorState
          title="Could not analyze model"
          message={analysisRes.error}
          onRetry={analysisRes.reload}
        />
      )}

      {normError && <div className="workspace-error" role="alert">{normError}</div>}
      {normNotice && <div className="model-notice" role="status">{normNotice}</div>}

      {analysis && (
        <div className="model-warnings">
          {analysis.missing_reason === "ascii_stl" && (
            <div className="model-banner model-banner-warn" role="status">
              <div>
                <strong>ASCII STL detected.</strong> Convert to binary STL to unlock full mesh
                properties, legality checks, and spatial cell deduplication.
              </div>
              {canNormalize && (
                <button
                  type="button"
                  className="btn btn-sm btn-primary"
                  disabled={normalizing}
                  onClick={() => void handleNormalize({ convert_ascii: true, units: "mm" })}
                >
                  {normalizing ? "Converting…" : "Convert to binary"}
                </button>
              )}
            </div>
          )}

          {analysis.unit_hint && (
            <div className="model-banner model-banner-warn" role="status">
              <div>
                <strong>Unit mismatch suspected ({analysis.unit_hint}).</strong>{" "}
                {analysis.unit_hint === "meters"
                  ? "Largest extent is ≤10 units — this model looks like meters instead of millimeters."
                  : "This model fits the regulation envelope when scaled from inches (×25.4)."}
              </div>
              {canNormalize && (
                <button
                  type="button"
                  className="btn btn-sm btn-primary"
                  disabled={normalizing}
                  onClick={() =>
                    void handleNormalize({
                      convert_ascii: true,
                      units: analysis.unit_hint === "meters" ? "m" : "in",
                    })
                  }
                >
                  {normalizing
                    ? "Scaling…"
                    : analysis.unit_hint === "meters"
                      ? "Scale m → mm"
                      : "Scale in → mm"}
                </button>
              )}
            </div>
          )}

          {analysis.mesh && !analysis.mesh.watertight && (
            <div className="model-banner model-banner-warn" role="status">
              <div>
                <strong>Mesh is not watertight.</strong> Open boundary edges can cause volume
                meshing leaks in CFD.
              </div>
            </div>
          )}
        </div>
      )}

      <div className="model-toolbar">
        <div className="inline-actions">
          {downloadHref && (
            <a href={downloadHref} download={path.split("/").pop()} className="btn btn-sm">
              <Icon name="download" size={14} />
              <span>Download {isStep ? "CAD" : "STL"}</span>
            </a>
          )}
          <Link to={compareHref} className="btn btn-sm">
            <Icon name="diff" size={14} />
            <span>Compare</span>
          </Link>
          {isStep && (
            <div className="cad-seg-bar" role="group" aria-label="Tessellation quality">
              {(["draft", "standard", "fine"] as const).map((q) => (
                <button
                  key={q}
                  type="button"
                  className={`cad-seg-btn ${quality === q ? "is-active" : ""}`}
                  onClick={() => setQuality(q)}
                >
                  {q}
                </button>
              ))}
            </div>
          )}
          {isStep && canNormalize && analysis?.mesh && (
            <button
              type="button"
              className="btn btn-sm"
              disabled={exportingStl}
              onClick={() => void handleExportStl()}
            >
              {exportingStl ? "Exporting…" : "Export binary STL"}
            </button>
          )}
        </div>
        <div className="inline-actions">
          {cfdReason && canWrite && !staticDemo && (
            <span className="muted cfd-disabled-reason" title={cfdReason}>
              {cfdReason}
            </span>
          )}
          {canWrite && !staticDemo && (
            <button
              type="button"
              className="btn btn-sm btn-primary"
              disabled={!cfdEnabled}
              title={cfdReason}
              onClick={() => {
                if (onRunCfd && analysis) onRunCfd(analysis);
                else setCfdOpen(true);
              }}
            >
              <Icon name="play" size={14} />
              <span>Run CFD on this model</span>
            </button>
          )}
        </div>
      </div>

      <div className="model-grid">
        <section className="section-panel model-viewport-card">
          <div className="file-viewport model-viewport">
            {meshRes.error ? (
              <ErrorState
                title="Could not load 3D mesh"
                message={meshRes.error}
                onRetry={meshRes.reload}
              />
            ) : (
              <Viewport3D
                baseMesh={null}
                headMesh={meshRes.data}
                meshDiff={null}
                geometryCheck={geometryCheck}
                meshPath={path}
                baseLabel=""
                headLabel={rev.length === 64 ? rev.slice(0, 10) : rev}
                loading={meshRes.loading}
                expanded={expanded}
                onToggleExpand={() => setExpanded((v) => !v)}
                theme={theme}
              />
            )}
          </div>
        </section>

        <aside className="section-panel model-properties" aria-label="Model properties">
          <div className="section-panel-head">
            <span className="section-panel-title">Model properties</span>
            {analysis?.regulation_profile && (
              <span className="reg-tag">{analysis.regulation_profile}</span>
            )}
          </div>

          {analysisRes.loading && !analysis && <LoadingState message="Analyzing mesh…" />}

          {analysis && (
            <div className="model-props-body">
              {analysis.dimensions && (
                <div className="model-prop-section">
                  <h3>Dimensions (mm)</h3>
                  <div className="model-dim-grid mono">
                    <div>
                      <span className="muted">Chord (X)</span>
                      <strong>{analysis.dimensions.chord_mm.toFixed(1)}</strong>
                    </div>
                    <div>
                      <span className="muted">Span (Y)</span>
                      <strong>{analysis.dimensions.span_mm.toFixed(1)}</strong>
                    </div>
                    <div>
                      <span className="muted">Height (Z)</span>
                      <strong>{analysis.dimensions.height_mm.toFixed(1)}</strong>
                    </div>
                  </div>
                </div>
              )}

              {analysis.mesh ? (
                <div className="model-prop-section">
                  <h3>Geometry &amp; manifold</h3>
                  <div className="kv-list">
                    <div className="kv-row">
                      <span className="kv-key">Triangles</span>
                      <span className="kv-val mono">{analysis.mesh.triangle_count.toLocaleString()}</span>
                    </div>
                    <div className="kv-row">
                      <span className="kv-key">Vertices</span>
                      <span className="kv-val mono">{analysis.mesh.vertex_count.toLocaleString()}</span>
                    </div>
                    <div className="kv-row">
                      <span className="kv-key">Watertight</span>
                      <span className="kv-val">
                        <span className={analysis.mesh.watertight ? "delta-good" : "delta-bad"}>
                          {analysis.mesh.watertight ? "Watertight" : "Open edges"}
                        </span>
                      </span>
                    </div>
                    <div className="kv-row">
                      <span className="kv-key">Frontal area</span>
                      <span className="kv-val mono">{analysis.mesh.frontal_area_m2.toFixed(4)} m²</span>
                    </div>
                    <div className="kv-row">
                      <span className="kv-key">Surface area</span>
                      <span className="kv-val mono">{(analysis.mesh.surface_area_mm2 / 1e6).toFixed(4)} m²</span>
                    </div>
                    <div className="kv-row">
                      <span className="kv-key">Volume</span>
                      <span className="kv-val mono">{analysis.mesh.volume_cm3.toFixed(1)} cm³</span>
                    </div>
                    <div className="kv-row">
                      <span className="kv-key">Defects</span>
                      <span className="kv-val mono">
                        {analysis.mesh.degenerate_count} deg · {analysis.mesh.duplicate_count} dup ·{" "}
                        {analysis.mesh.non_finite_count} NaN
                      </span>
                    </div>
                  </div>
                </div>
              ) : (
                <div className="model-prop-section">
                  <h3>Geometry metadata</h3>
                  <p className="muted">
                    {analysis.missing_reason === "ascii_stl"
                      ? "Unavailable for ASCII STL until converted to binary."
                      : analysis.missing_reason === "too_large"
                        ? "Mesh exceeds codec inspection limit."
                        : "Unsupported mesh format."}
                  </p>
                </div>
              )}

              {analysis.parts && analysis.parts.length > 0 && (
                <div className="model-prop-section">
                  <h3>Assembly parts ({analysis.parts.length})</h3>
                  <div className="part-tree-list">
                    <button
                      type="button"
                      className={`part-tree-item ${selectedPart === "" ? "is-active" : ""}`}
                      onClick={() => setSelectedPart("")}
                    >
                      <span>All parts</span>
                      <span className="muted mono">{analysis.mesh?.triangle_count.toLocaleString()} tris</span>
                    </button>
                    {analysis.parts.map((part) => (
                      <button
                        key={part.id}
                        type="button"
                        className={`part-tree-item ${selectedPart === part.id ? "is-active" : ""}`}
                        onClick={() => setSelectedPart(part.id)}
                      >
                        <span className="mono">{part.name}</span>
                        <span className="muted mono">{part.triangle_count.toLocaleString()} tris</span>
                      </button>
                    ))}
                  </div>
                </div>
              )}

              {analysis.legality && (
                <div className="model-prop-section">
                  <h3>Legality envelope</h3>
                  {!analysis.legality.known ? (
                    <p className="muted">
                      Unknown regulation profile <code>{analysis.legality.regulation_profile}</code> — no legality box defined.
                    </p>
                  ) : (
                    <div className="kv-list">
                      <div className="kv-row">
                        <span className="kv-key">Status</span>
                        <span className="kv-val">
                          <span className={analysis.legality.compliant ? "delta-good" : "delta-bad"}>
                            {analysis.legality.compliant
                              ? "Compliant"
                              : `${analysis.legality.violations.length} violation(s)`}
                          </span>
                        </span>
                      </div>
                      {analysis.legality.margins_mm && (["x", "y", "z"] as const).map((axis) => {
                        const m = analysis.legality!.margins_mm![axis];
                        return (
                          <div key={axis} className="kv-row">
                            <span className="kv-key">{axis.toUpperCase()} margins</span>
                            <span className="kv-val mono">
                              <span className={m.min_margin_mm < 0 ? "delta-bad" : ""}>
                                min {m.min_margin_mm >= 0 ? "+" : ""}{m.min_margin_mm.toFixed(1)}
                              </span>
                              {" · "}
                              <span className={m.max_margin_mm < 0 ? "delta-bad" : ""}>
                                max {m.max_margin_mm >= 0 ? "+" : ""}{m.max_margin_mm.toFixed(1)}
                              </span>{" "}
                              mm
                            </span>
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>
              )}

              <div className="model-prop-section">
                <h3>Storage</h3>
                <div className="kv-list">
                  <div className="kv-row">
                    <span className="kv-key">File size</span>
                    <span className="kv-val mono">{fmtBytes(analysis.storage.size_bytes)}</span>
                  </div>
                  <div className="kv-row">
                    <span className="kv-key">Codec</span>
                    <span className="kv-val mono">{analysis.storage.encoding ?? "—"}</span>
                  </div>
                  {analysis.storage.compression_ratio && (
                    <div className="kv-row">
                      <span className="kv-key">Compression</span>
                      <span className="kv-val mono">{analysis.storage.compression_ratio.toFixed(2)}×</span>
                    </div>
                  )}
                  {analysis.storage.fallback_reason && (
                    <div className="kv-row">
                      <span className="kv-key">Fallback</span>
                      <span className="kv-val mono">{analysis.storage.fallback_reason}</span>
                    </div>
                  )}
                </div>
              </div>

              {status?.status.locks.find((l) => l.path === path) && (
                <div className="model-prop-section">
                  <h3>Lock</h3>
                  <p className="muted">
                    Locked by <strong>{status.status.locks.find((l) => l.path === path)?.owner}</strong>
                  </p>
                </div>
              )}
            </div>
          )}
        </aside>
      </div>
      <CfdStudyDialog
        open={cfdOpen}
        kind="stl_cfd"
        rev={analysis?.rev || rev}
        path={path}
        defaultUnits={analysis?.unit_hint === "meters" ? "m" : analysis?.unit_hint === "inches" ? "in" : "auto"}
        onClose={() => setCfdOpen(false)}
      />
    </div>
  );
};
