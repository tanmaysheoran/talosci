import React, { useRef, useState } from "react";
import { humanizeIdentifier, humanizeProfile, humanizeStage } from "../../core/formatLabel";
import { ResizeHandle } from "../ui/ResizeHandle";
import { Timestamp } from "../ui/Timestamp";
import { ParameterValue } from "../diff/ParameterValue";
import type { DagNode, DagPayload } from "../../types";

interface DagGraphProps {
  dag: DagPayload | null;
  loading: boolean;
  stages?: Record<string, string>;
}

export const DagGraph: React.FC<DagGraphProps> = ({ dag, loading, stages }) => {
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const splitRef = useRef<HTMLDivElement | null>(null);
  const [leftPct, setLeftPct] = useState<number>(50);

  if (!dag && loading) {
    return (
      <div className="page-container">
        <section className="section-panel">
          <div className="section-panel-head">
            <span style={{ display: "inline-flex", alignItems: "center", gap: 8 }}>
              <span className="spinner" />
              <span className="section-panel-title">Loading simulation pipeline…</span>
            </span>
          </div>
          <div className="dag-rail">
            {Array.from({ length: 4 }).map((_, i) => (
              <span key={i} className="skeleton" style={{ flex: "1 0 220px", height: 92 }} />
            ))}
          </div>
        </section>
      </div>
    );
  }

  if (!dag || dag.nodes.length === 0) {
    return (
      <div className="page-container" style={{ color: "var(--ink-muted)" }}>
        No pipeline derivations recorded on <span className="mono">{dag?.rev ?? "HEAD"}</span>.
      </div>
    );
  }

  const activeNode: DagNode =
    dag.nodes.find((n) => n.id === selectedId) ?? dag.nodes[dag.nodes.length - 1];

  return (
    <div className={`page-container surface-updatable ${loading ? "is-loading" : ""}`}>
      <section className="section-panel">
        <div className="section-panel-head">
          <div>
            <span className="section-panel-title">Simulation pipeline</span>
            <span className="mono" style={{ marginLeft: 10, fontSize: 12, color: "var(--ink-muted)" }}>
              {dag.rev} @ {dag.snapshot.id.slice(0, 12)}
            </span>
          </div>
          <span className="pill mono">
            {loading && <span className="spinner" style={{ width: 11, height: 11 }} />}
            {dag.project?.regulation_profile ? humanizeProfile(dag.project.regulation_profile) : "Custom"} · {dag.nodes.length} stages
          </span>
        </div>

        <div className="dag-rail">
          {dag.nodes.map((node, idx) => (
            <React.Fragment key={node.id}>
              <button
                type="button"
                className={`dag-stage-btn ${activeNode.id === node.id ? "is-selected" : ""}`}
                data-run-state={stages?.[node.id]}
                onClick={() => setSelectedId(node.id)}
              >
                <div
                  style={{
                    display: "flex",
                    justifyContent: "space-between",
                    alignItems: "center",
                    marginBottom: 6,
                  }}
                >
                  <span style={{ fontWeight: 600, fontSize: 13 }} title={node.id}>
                    {humanizeStage(node.id)}
                  </span>
                  <span className="mono delta-good" style={{ fontSize: 11.5 }}>
                    {((node.compute?.wall_seconds ?? 0) * 1000).toFixed(1)} ms
                  </span>
                </div>
                {stages?.[node.id] && <div className="chart-readout">
                  {stages[node.id] === "stage_started" ? "Running…" : stages[node.id].replaceAll("_", " ")}
                </div>}
                <div className="mono" style={{ fontSize: 11.5, color: "var(--ink-secondary)" }}>
                  {node.solver ? `${node.solver.name} v${node.solver.version}` : node.worker}
                </div>
                <div
                  className="mono"
                  style={{ fontSize: 11, color: "var(--ink-muted)", marginTop: 8 }}
                >
                  key {node.derivation_key ? node.derivation_key.slice(0, 14) : "—"} ·{" "}
                  {(node.compute?.atr_units ?? 0).toFixed(4)} AU
                </div>
              </button>
              {idx < dag.nodes.length - 1 && (
                <div className="dag-connector" aria-hidden="true">
                  <svg width="16" height="16" viewBox="0 0 16 16" fill="none">
                    <path
                      d="M3 8h10m0 0-3.5-3.5M13 8l-3.5 3.5"
                      stroke="currentColor"
                      strokeWidth="1.4"
                      strokeLinecap="round"
                      strokeLinejoin="round"
                    />
                  </svg>
                </div>
              )}
            </React.Fragment>
          ))}
        </div>
      </section>

      <div
        ref={splitRef}
        className="section-panel"
        style={{ display: "flex", flexDirection: "row", flexWrap: "nowrap" }}
      >
        <div style={{ flex: `0 0 ${leftPct}%`, minWidth: 260, overflow: "hidden" }}>
          <div className="section-panel-head">
            <span className="section-panel-title" title={activeNode.id}>
              Stage provenance · {humanizeStage(activeNode.id)}
            </span>
            <span className="mono" style={{ fontSize: 11.5, color: "var(--ink-muted)" }}>
              {activeNode.derivation_id?.slice(0, 12) ?? "—"}
            </span>
          </div>
          <div className="kv-list">
            <div className="kv-row">
              <span className="kv-key">Worker</span>
              <span className="kv-val">{activeNode.worker}</span>
            </div>
            <div className="kv-row">
              <span className="kv-key">Solver digest</span>
              <span className="kv-val">{activeNode.solver?.digest ?? "—"}</span>
            </div>
            <div className="kv-row">
              <span className="kv-key">Derivation key</span>
              <span className="kv-val">{activeNode.derivation_key?.slice(0, 28) ?? "—"}</span>
            </div>
            <div className="kv-row">
              <span className="kv-key">Actor</span>
              <span className="kv-val">
                {activeNode.actor ? `${activeNode.actor.id} (${activeNode.actor.type})` : "—"}
              </span>
            </div>
            <div className="kv-row">
              <span className="kv-key">Input artifacts</span>
              <div className="kv-val">
                {Object.entries(activeNode.input_artifacts).map(([k, h]) => (
                  <div key={k}>
                    <span className="muted" title={k}>{humanizeIdentifier(k)}</span> {h.slice(0, 14)}
                  </div>
                ))}
              </div>
            </div>
            <div className="kv-row">
              <span className="kv-key">Output artifacts</span>
              <div className="kv-val">
                {Object.entries(activeNode.output_artifacts).map(([k, h]) => (
                  <div key={k}>
                    <span className="muted" title={k}>{humanizeIdentifier(k)}</span> {h.slice(0, 14)}
                  </div>
                ))}
              </div>
            </div>
          </div>
        </div>

        <ResizeHandle
          orientation="vertical"
          ariaLabel="Resize provenance and stage metrics panels"
          onDragDelta={(dx) => {
            const w = splitRef.current?.clientWidth ?? 1200;
            if (w <= 0) return;
            setLeftPct((p) => Math.max(28, Math.min(72, p + (dx / w) * 100)));
          }}
          onDoubleClickReset={() => setLeftPct(50)}
        />

        <div style={{ flex: "1 1 0", minWidth: 260, overflow: "hidden" }}>
          <div className="section-panel-head">
            <span className="section-panel-title">Stage metrics</span>
            <span className="mono" style={{ fontSize: 11.5, color: "var(--ink-muted)" }}>
              {activeNode.created_at && <Timestamp value={activeNode.created_at} precision="seconds" />}
            </span>
          </div>
          <div className="kv-list">
            {Object.entries(activeNode.metrics).map(([k, v]) => (
              <div key={k} className="kv-row">
                <span className="kv-key" title={k}>{humanizeIdentifier(k)}</span>
                <span className="kv-val">
                  {typeof v === "number"
                    ? Number(v.toFixed(5))
                    : typeof v === "boolean"
                      ? v
                        ? "Yes"
                        : "No"
                      : <ParameterValue value={v} />}
                </span>
              </div>
            ))}
          </div>
        </div>
      </div>
    </div>
  );
};
