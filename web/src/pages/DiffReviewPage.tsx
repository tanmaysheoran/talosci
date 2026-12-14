import React, { useEffect, useMemo, useState } from "react";
import { fetchMeshPreview, fetchReportMarkdown } from "../api";
import { LapCharts } from "../components/LapCharts";
import { Viewport3D } from "../components/Viewport3D";
import type { EnrichedDiffPayload, MetricDelta, PreviewMeshData } from "../types";

interface DiffReviewPageProps {
  diff: EnrichedDiffPayload | null;
  baseRef: string;
  headRef: string;
  loading: boolean;
}

function fmtSigned(v: number | null | undefined, digits = 3, unit = ""): string {
  if (v === null || v === undefined) return "—";
  const sign = v > 0 ? "+" : "";
  return `${sign}${v.toFixed(digits)}${unit}`;
}

function fmtMetricTile(
  label: string,
  m: MetricDelta | null | undefined,
  digits = 3,
  higherIsBetter: boolean | null = true,
  suffix = ""
) {
  const headStr = m?.head !== null && m?.head !== undefined ? `${m.head.toFixed(digits)}${suffix}` : "—";
  const baseStr = m?.base !== null && m?.base !== undefined ? `${m.base.toFixed(digits)}${suffix}` : "—";
  const d = m?.delta ?? null;
  let cls = "delta-neutral";
  if (d !== null && Math.abs(d) > 1e-6 && higherIsBetter !== null) {
    cls = (higherIsBetter ? d > 0 : d < 0) ? "delta-good" : "delta-bad";
  }
  const pct = m?.pct !== null && m?.pct !== undefined ? ` (${m.pct >= 0 ? "+" : ""}${m.pct.toFixed(1)}%)` : "";
  return (
    <div className="kpi-tile">
      <div className="kpi-label">{label}</div>
      <div className="kpi-value mono">{headStr}</div>
      <div className="kpi-sub mono">
        <span className={cls}>
          {fmtSigned(d, digits, suffix)}
          {pct}
        </span>{" "}
        <span style={{ color: "#64748b" }}>from {baseStr}</span>
      </div>
    </div>
  );
}

export const DiffReviewPage: React.FC<DiffReviewPageProps> = ({
  diff,
  baseRef,
  headRef,
  loading,
}) => {
  const [selectedMeshPath, setSelectedMeshPath] = useState<string>("");
  const [baseMesh, setBaseMesh] = useState<PreviewMeshData | null>(null);
  const [headMesh, setHeadMesh] = useState<PreviewMeshData | null>(null);
  const [meshLoading, setMeshLoading] = useState(false);
  const [selectedCircuit, setSelectedCircuit] = useState<string>("");
  const [reportModal, setReportModal] = useState<{ title: string; content: string } | null>(null);
  const [copied, setCopied] = useState(false);

  // Choose default mesh path and default circuit whenever diff loads
  useEffect(() => {
    if (!diff) return;
    if (diff.mesh_paths.length > 0 && !diff.mesh_paths.includes(selectedMeshPath)) {
      setSelectedMeshPath(diff.mesh_paths[0]);
    }
    if (diff.circuits.length > 0 && !diff.circuits.some((c) => c.circuit === selectedCircuit)) {
      setSelectedCircuit(diff.circuits[0].circuit);
    }
  }, [diff, selectedMeshPath, selectedCircuit]);

  // Load interactive 3D preview meshes for Base & Head directly from Rust mesh-cells-v1 GEOM cells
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

  const openReport = async (format: "markdown" | "fsae_design") => {
    try {
      const md = await fetchReportMarkdown(baseRef, headRef, format);
      setReportModal({
        title: format === "fsae_design" ? "FSAE Design Justification Brief" : "Engineering PR Review Report",
        content: md,
      });
      setCopied(false);
    } catch {
      // ignore
    }
  };

  if (loading && !diff) {
    return (
      <div className="card">
        <div className="card-body">Computing 3D geometry diff &amp; telemetry deltas…</div>
      </div>
    );
  }

  if (!diff) {
    return (
      <div className="card">
        <div className="card-body" style={{ color: "#94a3b8" }}>
          Select Base and Head snapshots to inspect 3D geometry, aerodynamic balance, and lap-time deltas.
        </div>
      </div>
    );
  }

  const gs = diff.gate_summary;
  const geomHead = diff.geometry_check.head;
  const violations = geomHead?.violations ?? [];
  const activeTrace = selectedCircuit ? diff.traces[selectedCircuit] ?? [] : [];

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      {/* Hero 3D Interactive CAD Viewport + Telemetry Summary */}
      <div className="hero-grid">
        <Viewport3D
          baseMesh={baseMesh}
          headMesh={headMesh}
          meshDiff={activeMeshDiff}
          geometryCheck={geomHead}
          meshPath={selectedMeshPath}
          baseLabel={`${baseRef} (${diff.base_snapshot.id.slice(0, 8)})`}
          headLabel={`${headRef} (${diff.head_snapshot.id.slice(0, 8)})`}
          loading={meshLoading}
        />

        {/* Right Telemetry Summary Rail */}
        <div style={{ display: "flex", flexDirection: "column", gap: 14 }}>
          <div className="card">
            <div className="card-header">
              <span className="card-title">Review Verdict</span>
              <div style={{ display: "flex", gap: 6 }}>
                <button type="button" className="btn btn-xs" onClick={() => openReport("markdown")}>
                  PR Report
                </button>
                <button type="button" className="btn btn-xs" onClick={() => openReport("fsae_design")}>
                  FSAE Brief
                </button>
              </div>
            </div>
            <div className="card-body" style={{ display: "flex", flexDirection: "column", gap: 10 }}>
              <div style={{ display: "flex", alignItems: "center", justifyContent: "space-between" }}>
                <span
                  className={`badge ${
                    gs.failed > 0 ? "badge-fail" : gs.warned > 0 ? "badge-warn" : "badge-pass"
                  }`}
                >
                  {gs.failed > 0 ? "GATES FAILED" : gs.warned > 0 ? "PASS WITH WARNINGS" : "ALL GATES PASS"}
                </span>
                <span className="mono" style={{ fontSize: 11.5, color: "#94a3b8" }}>
                  {gs.passed} pass · {gs.warned} warn · {gs.failed} fail
                </span>
              </div>

              <div className="mono" style={{ fontSize: 12, color: "#cbd5e1" }}>
                {diff.head_snapshot.snapshot.message}
              </div>

              <div className="kpi-grid">
                {fmtMetricTile("Weighted Lap", diff.weighted_lap_time_s, 3, false, "s")}
                {fmtMetricTile("Full-Car L/D", diff.aero_delta.full_car.l_over_d, 3, true)}
                {fmtMetricTile("Full-Car CL", diff.aero_delta.full_car.cl, 3, true)}
                {fmtMetricTile("Full-Car CD", diff.aero_delta.full_car.cd, 3, false)}
                {fmtMetricTile(
                  "Front Balance",
                  diff.aero_delta.full_car.front_balance_pct,
                  2,
                  null,
                  "%"
                )}
                <div className="kpi-tile">
                  <div className="kpi-label">3D Max Hausdorff</div>
                  <div className="kpi-value mono">
                    {activeMeshDiff ? `${activeMeshDiff.max_dev_mm.toFixed(2)} mm` : "0.00 mm"}
                  </div>
                  <div className="kpi-sub mono">
                    {activeMeshDiff ? (
                      <>
                        p95 {activeMeshDiff.p95_dev_mm.toFixed(2)} ·{" "}
                        <span style={{ color: "#10b981" }}>
                          {(activeMeshDiff.cell_reuse_ratio * 100).toFixed(0)}% reuse
                        </span>
                      </>
                    ) : (
                      "geometry unchanged"
                    )}
                  </div>
                </div>
              </div>
            </div>
          </div>

          {/* Geometry & Rulebook Compliance Card */}
          <div className="card">
            <div className="card-header">
              <span className="card-title">Geometry &amp; Rulebook Compliance</span>
              <span className={`badge ${violations.length === 0 ? "badge-pass" : "badge-fail"}`}>
                {violations.length === 0
                  ? `${geomHead?.regulation_profile ?? "LEGAL"} OK`
                  : `${violations.length} VIOLATIONS`}
              </span>
            </div>
            <div className="card-body">
              {activeMeshDiff ? (
                <table className="data-table mono" style={{ fontSize: 12 }}>
                  <tbody>
                    <tr>
                      <td style={{ color: "#94a3b8" }}>Storage Codec</td>
                      <td className="right">{activeMeshDiff.encoding_b}</td>
                    </tr>
                    <tr>
                      <td style={{ color: "#94a3b8" }}>Watertight Manifold</td>
                      <td className="right">
                        <span className={activeMeshDiff.watertight_b ? "delta-good" : "delta-bad"}>
                          {activeMeshDiff.watertight_b ? "TRUE" : "FALSE"}
                        </span>
                      </td>
                    </tr>
                    <tr>
                      <td style={{ color: "#94a3b8" }}>Frontal Area</td>
                      <td className="right">
                        {activeMeshDiff.frontal_area_b_m2.toFixed(4)} m²{" "}
                        {activeMeshDiff.frontal_area_delta_pct !== null && (
                          <span style={{ color: "#94a3b8" }}>
                            ({activeMeshDiff.frontal_area_delta_pct >= 0 ? "+" : ""}
                            {activeMeshDiff.frontal_area_delta_pct.toFixed(2)}%)
                          </span>
                        )}
                      </td>
                    </tr>
                    <tr>
                      <td style={{ color: "#94a3b8" }}>Cells Reused</td>
                      <td className="right" style={{ color: "#10b981" }}>
                        {activeMeshDiff.cells_reused}/{activeMeshDiff.cells_total_b} (
                        {(activeMeshDiff.cell_reuse_ratio * 100).toFixed(1)}%)
                      </td>
                    </tr>
                    <tr>
                      <td style={{ color: "#94a3b8" }}>BBox Δ (mm)</td>
                      <td className="right">
                        {activeMeshDiff.bbox_delta_mm
                          .map((v, i) => `${["X", "Y", "Z"][i]}${v >= 0 ? "+" : ""}${v.toFixed(1)}`)
                          .join(" ")}
                      </td>
                    </tr>
                  </tbody>
                </table>
              ) : (
                <div style={{ color: "#94a3b8", fontSize: 12 }}>No STL surface change between refs.</div>
              )}
              {violations.length > 0 && (
                <div style={{ marginTop: 8, color: "#fca5a5", fontSize: 11.5 }} className="mono">
                  {violations.map((v, i) => (
                    <div key={i}>• {v}</div>
                  ))}
                </div>
              )}
            </div>
          </div>
        </div>
      </div>

      {/* Multi-Circuit Lap Time Table & Synchronized Telemetry Plots */}
      {diff.circuits.length > 0 && (
        <div className="card">
          <div className="card-header">
            <span className="card-title">
              Multi-Circuit Lap Time, Sector Splits &amp; Synchronized Telemetry
            </span>
            <span className="mono" style={{ fontSize: 11.5, color: "#94a3b8" }}>
              Click any circuit row to inspect its 2D GPS track map, speed trace &amp; G-G envelope
            </span>
          </div>
          <div className="card-body" style={{ display: "flex", flexDirection: "column", gap: 14 }}>
            <div style={{ overflowX: "auto" }}>
              <table className="data-table mono">
                <thead>
                  <tr>
                    <th>Circuit</th>
                    <th>Category</th>
                    <th className="right">Base (s)</th>
                    <th className="right">Head (s)</th>
                    <th className="right">Δ Lap (s)</th>
                    <th className="right">Δ S1 / S2 / S3 (s)</th>
                    <th className="right">Top Speed (km/h)</th>
                    <th className="right">Peak Lat G</th>
                  </tr>
                </thead>
                <tbody>
                  {diff.circuits.map((c) => {
                    const dt = c.delta_lap_time_s;
                    const dtCls =
                      dt === null ? "delta-neutral" : dt < -1e-4 ? "delta-good" : dt > 1e-4 ? "delta-bad" : "delta-neutral";
                    const isSel = c.circuit === selectedCircuit;
                    return (
                      <tr
                        key={c.circuit}
                        className={`clickable ${isSel ? "selected" : ""}`}
                        onClick={() => setSelectedCircuit(c.circuit)}
                      >
                        <td style={{ fontWeight: 600, color: isSel ? "#38bdf8" : "#f1f5f9" }}>
                          {c.circuit}
                        </td>
                        <td>
                          <span className="badge badge-neutral">{c.category}</span>
                        </td>
                        <td className="right">{c.base_lap_time_s?.toFixed(3) ?? "—"}</td>
                        <td className="right">{c.head_lap_time_s?.toFixed(3) ?? "—"}</td>
                        <td className={`right ${dtCls}`} style={{ fontWeight: 700 }}>
                          {fmtSigned(dt, 3, "s")}
                        </td>
                        <td className="right">
                          {c.delta_sectors_s.length > 0
                            ? c.delta_sectors_s.map((s, idx) => (
                                <span
                                  key={idx}
                                  className={s < -1e-4 ? "delta-good" : s > 1e-4 ? "delta-bad" : "delta-neutral"}
                                  style={{ marginLeft: idx > 0 ? 6 : 0 }}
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
                                c.delta_top_speed_kmh >= 0 ? "delta-good" : "delta-warn"
                              }
                            >
                              ({c.delta_top_speed_kmh >= 0 ? "+" : ""}
                              {c.delta_top_speed_kmh.toFixed(1)})
                            </span>
                          )}
                        </td>
                        <td className="right">{c.head_max_lat_g?.toFixed(2) ?? "—"} G</td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>

            {selectedCircuit && <LapCharts circuitName={selectedCircuit} trace={activeTrace} />}
          </div>
        </div>
      )}

      {/* Bottom 2-Column: Parameter Diff + Gate Scorecard */}
      <div className="two-col">
        <div className="card">
          <div className="card-header">
            <span className="card-title">Semantic YAML Parameter Diff</span>
            <span className="badge badge-info mono">{allParamDiffs.length} changes</span>
          </div>
          <div className="card-body" style={{ overflowX: "auto" }}>
            {allParamDiffs.length > 0 ? (
              <table className="data-table mono">
                <thead>
                  <tr>
                    <th>File</th>
                    <th>Parameter</th>
                    <th className="right">Base</th>
                    <th className="right">Head</th>
                    <th className="right">Delta</th>
                  </tr>
                </thead>
                <tbody>
                  {allParamDiffs.map((r, i) => (
                    <tr key={i}>
                      <td style={{ color: "#94a3b8" }}>{r.file}</td>
                      <td>{r.key}</td>
                      <td className="right">{String(r.oldVal ?? "—")}</td>
                      <td className="right" style={{ color: "#7dd3fc" }}>
                        {String(r.newVal ?? "—")}
                      </td>
                      <td className="right" style={{ fontWeight: 600 }}>
                        {r.numericDelta !== null && r.numericDelta !== undefined
                          ? `${r.numericDelta >= 0 ? "+" : ""}${Number(r.numericDelta.toFixed(5))}${
                              r.pctDelta !== null && r.pctDelta !== undefined
                                ? ` (${r.pctDelta >= 0 ? "+" : ""}${r.pctDelta.toFixed(1)}%)`
                                : ""
                            }`
                          : "changed"}
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : (
              <div style={{ color: "#94a3b8" }}>No structured YAML/JSON parameter deltas.</div>
            )}
          </div>
        </div>

        <div className="card">
          <div className="card-header">
            <span className="card-title">Declarative Regression Gates</span>
            <span className="mono" style={{ fontSize: 11, color: "#94a3b8" }}>
              AST-evaluated (zero eval)
            </span>
          </div>
          <div className="card-body" style={{ overflowX: "auto" }}>
            {diff.gates.length > 0 ? (
              <table className="data-table mono">
                <thead>
                  <tr>
                    <th>Gate</th>
                    <th>Stage</th>
                    <th>Status</th>
                    <th>Expression &amp; Detail</th>
                  </tr>
                </thead>
                <tbody>
                  {diff.gates.map((g) => (
                    <tr key={g.name}>
                      <td style={{ fontWeight: 600 }}>{g.name}</td>
                      <td style={{ color: "#94a3b8" }}>{g.stage}</td>
                      <td>
                        <span
                          className={`badge ${
                            g.status === "pass"
                              ? "badge-pass"
                              : g.status === "warn"
                                ? "badge-warn"
                                : g.status === "fail"
                                  ? "badge-fail"
                                  : "badge-neutral"
                          }`}
                        >
                          {g.status.toUpperCase()}
                        </span>
                      </td>
                      <td>
                        <div style={{ color: "#e2e8f0" }}>{g.expression}</div>
                        <div style={{ fontSize: 11, color: "#94a3b8" }}>{g.detail}</div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            ) : (
              <div style={{ color: "#94a3b8" }}>No gates declared in talos.yaml.</div>
            )}
          </div>
        </div>
      </div>

      {/* Report Modal */}
      {reportModal && (
        <div className="modal-backdrop" onClick={() => setReportModal(null)}>
          <div className="modal-card" onClick={(e) => e.stopPropagation()}>
            <div className="card-header">
              <span className="card-title">{reportModal.title}</span>
              <div style={{ display: "flex", gap: 8 }}>
                <button
                  type="button"
                  className="btn btn-xs btn-primary"
                  onClick={() => {
                    navigator.clipboard?.writeText(reportModal.content);
                    setCopied(true);
                  }}
                >
                  {copied ? "Copied!" : "Copy Markdown"}
                </button>
                <button
                  type="button"
                  className="btn btn-xs"
                  onClick={() => setReportModal(null)}
                >
                  Close
                </button>
              </div>
            </div>
            <pre className="modal-pre">{reportModal.content}</pre>
          </div>
        </div>
      )}
    </div>
  );
};
