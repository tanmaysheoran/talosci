import React, { useEffect, useMemo, useState } from "react";
import { fetchMeshPreview } from "../api";
import { LapCharts } from "../components/LapCharts";
import { ReportModal, type ReportFormat } from "../components/ReportModal";
import { ResizeHandle } from "../components/ResizeHandle";
import { Viewport3D } from "../components/Viewport3D";
import type { ThemeSpec } from "../themes";
import type { EnrichedDiffPayload, MetricDelta, PreviewMeshData } from "../types";

interface DiffReviewPageProps {
  diff: EnrichedDiffPayload | null;
  baseRef: string;
  headRef: string;
  loading: boolean;
  theme: ThemeSpec;
}

type RailTab = "params" | "gates" | "geometry";

const DEFAULT_RAIL_W = 420;
const DEFAULT_STUDIO_H = 640;

function readSavedNum(key: string, fallback: number, min: number, max: number): number {
  try {
    const raw = window.localStorage.getItem(key);
    if (raw) {
      const v = Number(raw);
      if (Number.isFinite(v)) return Math.max(min, Math.min(max, v));
    }
  } catch {
    // ignore
  }
  return fallback;
}

function fmtSigned(v: number | null | undefined, digits = 3, unit = ""): string {
  if (v === null || v === undefined) return "—";
  const sign = v > 0 ? "+" : "";
  return `${sign}${v.toFixed(digits)}${unit}`;
}

function renderMetricCell(
  label: string,
  m: MetricDelta | null | undefined,
  digits = 3,
  higherIsBetter: boolean | null = true,
  suffix = ""
) {
  const headStr =
    m?.head !== null && m?.head !== undefined ? `${m.head.toFixed(digits)}${suffix}` : "—";
  const d = m?.delta ?? null;
  let cls = "delta-neutral";
  if (d !== null && Math.abs(d) > 1e-6 && higherIsBetter !== null) {
    cls = (higherIsBetter ? d > 0 : d < 0) ? "delta-good" : "delta-bad";
  }
  const pct =
    m?.pct !== null && m?.pct !== undefined
      ? ` (${m.pct >= 0 ? "+" : ""}${m.pct.toFixed(1)}%)`
      : "";
  return (
    <div className="metric-cell">
      <div className="metric-label">{label}</div>
      <div className="metric-value">{headStr}</div>
      <div className="metric-delta">
        <span className={cls}>
          {fmtSigned(d, digits, suffix)}
          {pct}
        </span>
      </div>
    </div>
  );
}

export const DiffReviewPage: React.FC<DiffReviewPageProps> = ({
  diff,
  baseRef,
  headRef,
  loading,
  theme,
}) => {
  const [selectedMeshPath, setSelectedMeshPath] = useState<string>("");
  const [baseMesh, setBaseMesh] = useState<PreviewMeshData | null>(null);
  const [headMesh, setHeadMesh] = useState<PreviewMeshData | null>(null);
  const [meshLoading, setMeshLoading] = useState(false);
  const [selectedCircuit, setSelectedCircuit] = useState<string>("");
  const [railTab, setRailTab] = useState<RailTab>("params");
  const [reportFormat, setReportFormat] = useState<ReportFormat | null>(null);

  // User drag-resizable layout state (persisted locally)
  const [railWidth, setRailWidth] = useState<number>(() =>
    readSavedNum("talos-rail-w", DEFAULT_RAIL_W, 290, 720)
  );
  const [studioHeight, setStudioHeight] = useState<number>(() =>
    readSavedNum("talos-studio-h", DEFAULT_STUDIO_H, 380, 920)
  );
  const [expanded, setExpanded] = useState(false);

  useEffect(() => {
    try {
      window.localStorage.setItem("talos-rail-w", String(Math.round(railWidth)));
      window.localStorage.setItem("talos-studio-h", String(Math.round(studioHeight)));
    } catch {
      // ignore
    }
  }, [railWidth, studioHeight]);

  useEffect(() => {
    if (!diff) return;
    if (diff.mesh_paths.length > 0 && !diff.mesh_paths.includes(selectedMeshPath)) {
      setSelectedMeshPath(diff.mesh_paths[0]);
    }
    if (diff.circuits.length > 0 && !diff.circuits.some((c) => c.circuit === selectedCircuit)) {
      setSelectedCircuit(diff.circuits[0].circuit);
    }
  }, [diff, selectedMeshPath, selectedCircuit]);

  useEffect(() => {
    if (!diff || !selectedMeshPath) {
      setBaseMesh(null);
      setHeadMesh(null);
      return;
    }
    let cancelled = false;
    setMeshLoading(true);
    Promise.all([
      fetchMeshPreview(baseRef, selectedMeshPath, "base"),
      fetchMeshPreview(headRef, selectedMeshPath, "head"),
    ])
      .then(([bm, hm]) => {
        if (!cancelled) {
          setBaseMesh(bm);
          setHeadMesh(hm);
        }
      })
      .finally(() => {
        if (!cancelled) setMeshLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [diff, baseRef, headRef, selectedMeshPath]);

  const activeMeshDiff = useMemo(() => {
    if (!diff) return null;
    const f = diff.files.find((x) => x.path === selectedMeshPath && x.mesh_diff);
    return f?.mesh_diff ?? diff.files.find((x) => x.mesh_diff)?.mesh_diff ?? null;
  }, [diff, selectedMeshPath]);

  const allParamDiffs = useMemo(() => {
    if (!diff) return [];
    const rows: Array<{
      file: string;
      key: string;
      oldVal: unknown;
      newVal: unknown;
      numericDelta: number | null | undefined;
      pctDelta: number | null | undefined;
    }> = [];
    for (const f of diff.files) {
      for (const pd of f.param_diffs ?? []) {
        rows.push({
          file: f.path,
          key: pd.key_path,
          oldVal: pd.old_value,
          newVal: pd.new_value,
          numericDelta: pd.numeric_delta,
          pctDelta: pd.pct_delta,
        });
      }
    }
    return rows;
  }, [diff]);

  const effectiveStudioHeight = expanded ? Math.max(studioHeight, 780) : studioHeight;

  // Initial skeleton before first diff arrives
  if (!diff && loading) {
    return (
      <div className="workbench-root">
        <section className="studio-split" style={{ height: effectiveStudioHeight }}>
          <div className="cad-viewport" style={{ display: "grid", placeItems: "center" }}>
            <span className="cad-loading-pill">
              <span className="spinner" />
              Computing 3D surface diff &amp; telemetry…
            </span>
          </div>
          <div className="splitter splitter-v" />
          <aside className="inspector-rail" style={{ width: railWidth, padding: 16, gap: 14 }}>
            <span className="skeleton" style={{ height: 22, width: "55%" }} />
            <span className="skeleton" style={{ height: 18, width: "90%" }} />
            <div style={{ display: "grid", gridTemplateColumns: "1fr 1fr", gap: 12, marginTop: 8 }}>
              {Array.from({ length: 6 }).map((_, i) => (
                <span key={i} className="skeleton" style={{ height: 58 }} />
              ))}
            </div>
            <span className="skeleton" style={{ height: 14, width: "100%", marginTop: 12 }} />
            <span className="skeleton" style={{ height: 14, width: "80%" }} />
            <span className="skeleton" style={{ height: 14, width: "88%" }} />
          </aside>
        </section>
      </div>
    );
  }

  if (!diff) {
    return (
      <div className="page-container" style={{ color: "var(--ink-secondary)" }}>
        Select base and head snapshots to inspect 3D geometry, aerodynamic balance, and lap deltas.
      </div>
    );
  }

  const gs = diff.gate_summary;
  const geomHead = diff.geometry_check.head;
  const violations = geomHead?.violations ?? [];
  const activeTrace = selectedCircuit ? diff.traces[selectedCircuit] ?? [] : [];
  const gateState = gs.failed > 0 ? "fail" : gs.warned > 0 ? "warn" : "pass";

  return (
    <div className="workbench-root">
      {/* Upper Drag-Resizable CAD Studio Split */}
      <section className="studio-split" style={{ height: effectiveStudioHeight }}>
        <Viewport3D
          baseMesh={baseMesh}
          headMesh={headMesh}
          meshDiff={activeMeshDiff}
          geometryCheck={geomHead}
          meshPath={selectedMeshPath}
          baseLabel={baseRef}
          headLabel={headRef}
          loading={meshLoading || loading}
          expanded={expanded}
          onToggleExpand={() => setExpanded((v) => !v)}
          theme={theme}
        />

        <ResizeHandle
          orientation="vertical"
          ariaLabel="Resize 3D viewport and inspector rail"
          onDragDelta={(delta) =>
            setRailWidth((w) => Math.max(290, Math.min(720, w - delta)))
          }
          onDoubleClickReset={() => setRailWidth(DEFAULT_RAIL_W)}
        />

        {/* Right Drag-Resizable Inspector Rail */}
        <aside
          className={`inspector-rail surface-updatable ${loading ? "is-loading" : ""}`}
          style={{ width: railWidth }}
          aria-label="Diff Inspector"
        >
          <div className="inspector-head">
            <div className="inspector-head-row">
              <span
                className={`pill ${
                  gateState === "fail"
                    ? "pill-fail"
                    : gateState === "warn"
                      ? "pill-warn"
                      : "pill-pass"
                }`}
              >
                <span className={`status-dot ${gateState}`} />
                {gs.failed > 0
                  ? `${gs.failed} gate failed`
                  : gs.warned > 0
                    ? `${gs.passed} pass · ${gs.warned} warn`
                    : `${gs.passed} gates pass`}
              </span>
              <div style={{ display: "inline-flex", gap: 6 }}>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => setReportFormat("markdown")}
                >
                  PR Report
                </button>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => setReportFormat("fsae_design")}
                >
                  FSAE Brief
                </button>
              </div>
            </div>
            <div className="inspector-commit-msg">{diff.head_snapshot.snapshot.message}</div>
            <div className="inspector-provenance">
              {diff.base_snapshot.id.slice(0, 8)} → {diff.head_snapshot.id.slice(0, 8)} ·{" "}
              {diff.head_snapshot.snapshot.author} ({diff.head_snapshot.snapshot.actor_type})
            </div>
          </div>

          <div className="metric-grid">
            {renderMetricCell("Weighted lap", diff.weighted_lap_time_s, 3, false, " s")}
            {renderMetricCell("Full-car L/D", diff.aero_delta.full_car.l_over_d, 3, true)}
            {renderMetricCell("Full-car CL", diff.aero_delta.full_car.cl, 3, true)}
            {renderMetricCell("Full-car CD", diff.aero_delta.full_car.cd, 3, false)}
            {renderMetricCell(
              "Front balance",
              diff.aero_delta.full_car.front_balance_pct,
              2,
              null,
              "%"
            )}
            <div className="metric-cell">
              <div className="metric-label">Max Hausdorff</div>
              <div className="metric-value">
                {activeMeshDiff ? `${activeMeshDiff.max_dev_mm.toFixed(2)} mm` : "0.00 mm"}
              </div>
              <div className="metric-delta">
                {activeMeshDiff
                  ? `p95 ${activeMeshDiff.p95_dev_mm.toFixed(2)} mm`
                  : "Unchanged surface"}
              </div>
            </div>
          </div>

          <div className="rail-tabs" role="tablist">
            <button
              type="button"
              role="tab"
              aria-selected={railTab === "params"}
              className={`rail-tab ${railTab === "params" ? "is-active" : ""}`}
              onClick={() => setRailTab("params")}
            >
              Parameters
              <span className="rail-tab-count">{allParamDiffs.length}</span>
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={railTab === "gates"}
              className={`rail-tab ${railTab === "gates" ? "is-active" : ""}`}
              onClick={() => setRailTab("gates")}
            >
              Gates
              <span className="rail-tab-count">{diff.gates.length}</span>
            </button>
            <button
              type="button"
              role="tab"
              aria-selected={railTab === "geometry"}
              className={`rail-tab ${railTab === "geometry" ? "is-active" : ""}`}
              onClick={() => setRailTab("geometry")}
            >
              Geometry
            </button>
          </div>

          <div className="rail-scroll">
            {railTab === "params" && (
              <div className="kv-list">
                {allParamDiffs.length === 0 ? (
                  <div className="kv-row" style={{ color: "var(--ink-muted)" }}>
                    No YAML or JSON parameter changes.
                  </div>
                ) : (
                  allParamDiffs.map((r, i) => (
                    <div key={i} className="param-row">
                      <div className="param-row-top">
                        <span className="param-key">{r.key}</span>
                        <span className="param-file">{r.file}</span>
                      </div>
                      <div className="param-values">
                        <span>
                          <span style={{ color: "var(--ink-muted)" }}>{String(r.oldVal ?? "—")}</span>{" "}
                          <span style={{ color: "var(--ink-muted)" }}>→</span>{" "}
                          <strong style={{ color: "var(--ink-primary)" }}>
                            {String(r.newVal ?? "—")}
                          </strong>
                        </span>
                        {r.numericDelta !== null && r.numericDelta !== undefined && (
                          <span className="pill mono">
                            {r.numericDelta >= 0 ? "+" : ""}
                            {Number(r.numericDelta.toFixed(4))}
                            {r.pctDelta !== null && r.pctDelta !== undefined
                              ? ` (${r.pctDelta >= 0 ? "+" : ""}${r.pctDelta.toFixed(1)}%)`
                              : ""}
                          </span>
                        )}
                      </div>
                    </div>
                  ))
                )}
              </div>
            )}

            {railTab === "gates" && (
              <div>
                {diff.gates.length === 0 ? (
                  <div className="kv-row" style={{ color: "var(--ink-muted)" }}>
                    No gates configured in talos.yaml.
                  </div>
                ) : (
                  diff.gates.map((g) => (
                    <div key={g.name} className="gate-row">
                      <div className="gate-row-head">
                        <span className="gate-name">{g.name}</span>
                        <span
                          className={`pill ${
                            g.status === "pass"
                              ? "pill-pass"
                              : g.status === "warn"
                                ? "pill-warn"
                                : g.status === "fail"
                                  ? "pill-fail"
                                  : ""
                          }`}
                        >
                          <span
                            className={`status-dot ${
                              g.status === "skipped" ? "neutral" : g.status
                            }`}
                          />
                          {g.status}
                        </span>
                      </div>
                      <div className="gate-expr">{g.expression}</div>
                      <div className="gate-detail">{g.detail}</div>
                    </div>
                  ))
                )}
              </div>
            )}

            {railTab === "geometry" && (
              <div className="kv-list">
                <div className="kv-row">
                  <span className="kv-key">Regulation box</span>
                  <span className="kv-val">
                    {violations.length === 0 ? (
                      <span className="delta-good">
                        {geomHead?.regulation_profile ?? "Compliant"} (0 violations)
                      </span>
                    ) : (
                      <span className="delta-bad">{violations.length} violations</span>
                    )}
                  </span>
                </div>
                {activeMeshDiff && (
                  <>
                    <div className="kv-row">
                      <span className="kv-key">Storage codec</span>
                      <span className="kv-val">{activeMeshDiff.encoding_b}</span>
                    </div>
                    <div className="kv-row">
                      <span className="kv-key">Watertight manifold</span>
                      <span className="kv-val">
                        <span className={activeMeshDiff.watertight_b ? "delta-good" : "delta-bad"}>
                          {activeMeshDiff.watertight_b ? "Valid" : "Open edges"}
                        </span>
                      </span>
                    </div>
                    <div className="kv-row">
                      <span className="kv-key">Triangles</span>
                      <span className="kv-val">
                        {activeMeshDiff.triangle_count_a.toLocaleString()} →{" "}
                        {activeMeshDiff.triangle_count_b.toLocaleString()}
                      </span>
                    </div>
                    <div className="kv-row">
                      <span className="kv-key">Frontal area</span>
                      <span className="kv-val">
                        {activeMeshDiff.frontal_area_b_m2.toFixed(4)} m²
                        {activeMeshDiff.frontal_area_delta_pct !== null &&
                          ` (${activeMeshDiff.frontal_area_delta_pct >= 0 ? "+" : ""}${activeMeshDiff.frontal_area_delta_pct.toFixed(2)}%)`}
                      </span>
                    </div>
                    <div className="kv-row">
                      <span className="kv-key">Spatial cells reused</span>
                      <span className="kv-val">
                        {activeMeshDiff.cells_reused}/{activeMeshDiff.cells_total_b} (
                        {(activeMeshDiff.cell_reuse_ratio * 100).toFixed(1)}%)
                      </span>
                    </div>
                    <div className="kv-row">
                      <span className="kv-key">Bounding box Δ</span>
                      <span className="kv-val">
                        {activeMeshDiff.bbox_delta_mm
                          .map((v, i) => `${["X", "Y", "Z"][i]} ${v >= 0 ? "+" : ""}${v.toFixed(1)}`)
                          .join(" · ")}{" "}
                        mm
                      </span>
                    </div>
                  </>
                )}
                {violations.map((v, i) => (
                  <div key={i} className="kv-row" style={{ color: "var(--status-fail-ink)" }}>
                    {v}
                  </div>
                ))}
              </div>
            )}
          </div>
        </aside>
      </section>

      {/* Horizontal Drag Splitter between 3D Studio and Telemetry Band */}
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

      {/* Lower Full-Bleed Multi-Circuit Telemetry Band */}
      {diff.circuits.length > 0 && (
        <section className={`telemetry-band surface-updatable ${loading ? "is-loading" : ""}`}>
          <div className="band-header">
            <div>
              <span className="band-title">Multi-circuit lap simulation</span>
              <span className="band-sub" style={{ marginLeft: 12 }}>
                Click any circuit row to inspect GPS track deltas · Drag dividers to resize charts
              </span>
            </div>
            <span className="mono" style={{ fontSize: 11.5, color: "var(--ink-muted)" }}>
              Rust QSS G-G-V RK2
            </span>
          </div>

          <div className="circuits-table-wrap">
            <table className="data-table mono">
              <thead>
                <tr>
                  <th>Circuit</th>
                  <th>Suite</th>
                  <th className="right">Base (s)</th>
                  <th className="right">Head (s)</th>
                  <th className="right">Lap Δ</th>
                  <th className="right">Sectors Δ (S1 / S2 / S3)</th>
                  <th className="right">Top speed (km/h)</th>
                  <th className="right">Peak lateral</th>
                </tr>
              </thead>
              <tbody>
                {diff.circuits.map((c) => {
                  const dt = c.delta_lap_time_s;
                  const dtCls =
                    dt === null
                      ? "delta-neutral"
                      : dt < -1e-4
                        ? "delta-good"
                        : dt > 1e-4
                          ? "delta-bad"
                          : "delta-neutral";
                  const isSel = c.circuit === selectedCircuit;
                  return (
                    <tr
                      key={c.circuit}
                      className={`is-clickable ${isSel ? "is-selected" : ""}`}
                      onClick={() => setSelectedCircuit(c.circuit)}
                    >
                      <td style={{ fontWeight: 600, color: "var(--ink-primary)" }}>
                        {c.circuit}
                      </td>
                      <td style={{ color: "var(--ink-muted)" }}>{c.category}</td>
                      <td className="right">{c.base_lap_time_s?.toFixed(3) ?? "—"}</td>
                      <td className="right">{c.head_lap_time_s?.toFixed(3) ?? "—"}</td>
                      <td className={`right ${dtCls}`} style={{ fontWeight: 600 }}>
                        {fmtSigned(dt, 3, " s")}
                      </td>
                      <td className="right">
                        {c.delta_sectors_s.length > 0
                          ? c.delta_sectors_s.map((s, idx) => (
                              <span
                                key={idx}
                                className={
                                  s < -1e-4
                                    ? "delta-good"
                                    : s > 1e-4
                                      ? "delta-bad"
                                      : "delta-neutral"
                                }
                                style={{ marginLeft: idx > 0 ? 8 : 0 }}
                              >
                                {s >= 0 ? "+" : ""}
                                {s.toFixed(3)}
                              </span>
                            ))
                          : "—"}
                      </td>
                      <td className="right">
                        {c.head_top_speed_kmh?.toFixed(1) ?? "—"}{" "}
                        {c.delta_top_speed_kmh !== null && (
                          <span
                            className={
                              c.delta_top_speed_kmh > 0.05
                                ? "delta-good"
                                : c.delta_top_speed_kmh < -0.05
                                  ? "delta-bad"
                                  : "delta-neutral"
                            }
                          >
                            ({c.delta_top_speed_kmh >= 0 ? "+" : ""}
                            {c.delta_top_speed_kmh.toFixed(1)})
                          </span>
                        )}
                      </td>
                      <td className="right">{c.head_max_lat_g?.toFixed(2) ?? "—"} g</td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>

          {selectedCircuit && (
            <LapCharts circuitName={selectedCircuit} trace={activeTrace} loading={loading} />
          )}
        </section>
      )}

      {/* Rendered Markdown Engineering Report Modal */}
      {reportFormat && (
        <ReportModal
          baseRef={baseRef}
          headRef={headRef}
          initialFormat={reportFormat}
          onClose={() => setReportFormat(null)}
        />
      )}
    </div>
  );
};
