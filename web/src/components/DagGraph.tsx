import React, { useState } from "react";
import type { DagNode, DagPayload } from "../types";

interface DagGraphProps {
  dag: DagPayload | null;
  loading: boolean;
}

export const DagGraph: React.FC<DagGraphProps> = ({ dag, loading }) => {
  const [selectedId, setSelectedId] = useState<string | null>(null);

  if (loading && !dag) {
    return (
      <div className="card">
        <div className="card-body">Loading simulation derivation DAG…</div>
      </div>
    );
  }

  if (!dag || dag.nodes.length === 0) {
    return (
      <div className="card">
        <div className="card-body" style={{ color: "#94a3b8" }}>
          No pipeline derivations found on snapshot <span className="mono">{dag?.rev ?? "HEAD"}</span>.
        </div>
      </div>
    );
  }

  const activeNode: DagNode =
    dag.nodes.find((n) => n.id === selectedId) ?? dag.nodes[dag.nodes.length - 1];

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <div className="card">
        <div className="card-header">
          <span className="card-title">
            Simulation DAG — {dag.project?.name ?? "Pipeline"} ({dag.rev} @{" "}
            {dag.snapshot.id.slice(0, 12)})
          </span>
          <span className="badge badge-info mono">
            {dag.project?.regulation_profile ?? "custom"} · {dag.nodes.length} stages
          </span>
        </div>
        <div className="card-body">
          <div className="dag-stage-strip">
            {dag.nodes.map((node, idx) => (
              <React.Fragment key={node.id}>
                <button
                  type="button"
                  className={`dag-node-card ${activeNode.id === node.id ? "selected" : ""}`}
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
                    <strong className="mono" style={{ fontSize: 13.5 }}>
                      {node.id}
                    </strong>
                    <span className="badge badge-pass mono">
                      {((node.compute?.wall_seconds ?? 0) * 1000).toFixed(1)} ms
                    </span>
                  </div>
                  <div className="mono" style={{ fontSize: 11, color: "#94a3b8", marginBottom: 8 }}>
                    {node.solver ? `${node.solver.name} v${node.solver.version}` : node.worker}
                  </div>
                  <div className="mono" style={{ fontSize: 10.5, color: "#64748b" }}>
                    key: {node.derivation_key ? node.derivation_key.slice(0, 14) : "—"}
                  </div>
                  <div className="mono" style={{ fontSize: 10.5, color: "#64748b", marginTop: 2 }}>
                    ATR: {(node.compute?.atr_units ?? 0).toFixed(4)} AU · actor:{" "}
                    {node.actor?.type ?? "human"}
                  </div>
                </button>
                {idx < dag.nodes.length - 1 && <div className="dag-arrow">→</div>}
              </React.Fragment>
            ))}
          </div>
        </div>
      </div>

      {/* Stage Inspector Drawer */}
      <div className="two-col">
        <div className="card">
          <div className="card-header">
            <span className="card-title">Stage Inspector — {activeNode.id}</span>
            <span className="badge badge-neutral mono">
              deriv {activeNode.derivation_id?.slice(0, 12) ?? "none"}
            </span>
          </div>
          <div className="card-body">
            <table className="data-table mono">
              <tbody>
                <tr>
                  <td style={{ color: "#94a3b8" }}>Worker</td>
                  <td>{activeNode.worker}</td>
                </tr>
                <tr>
                  <td style={{ color: "#94a3b8" }}>Solver Digest</td>
                  <td>{activeNode.solver?.digest ?? "—"}</td>
                </tr>
                <tr>
                  <td style={{ color: "#94a3b8" }}>Derivation Key</td>
                  <td>{activeNode.derivation_key ?? "—"}</td>
                </tr>
                <tr>
                  <td style={{ color: "#94a3b8" }}>Actor</td>
                  <td>
                    {activeNode.actor
                      ? `${activeNode.actor.id} (${activeNode.actor.type})`
                      : "—"}
                  </td>
                </tr>
                <tr>
                  <td style={{ color: "#94a3b8" }}>Inputs</td>
                  <td>
                    {Object.entries(activeNode.input_artifacts).map(([k, h]) => (
                      <div key={k}>
                        {k}: <span style={{ color: "#7dd3fc" }}>{h.slice(0, 14)}</span>
                      </div>
                    ))}
                  </td>
                </tr>
                <tr>
                  <td style={{ color: "#94a3b8" }}>Outputs</td>
                  <td>
                    {Object.entries(activeNode.output_artifacts).map(([k, h]) => (
                      <div key={k}>
                        {k}: <span style={{ color: "#6ee7b7" }}>{h.slice(0, 14)}</span>
                      </div>
                    ))}
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </div>

        <div className="card">
          <div className="card-header">
            <span className="card-title">Stage Physics &amp; Geometry Metrics</span>
            <span className="mono" style={{ fontSize: 11, color: "#94a3b8" }}>
              {activeNode.created_at ?? ""}
            </span>
          </div>
          <div className="card-body">
            <table className="data-table mono">
              <thead>
                <tr>
                  <th>Metric</th>
                  <th className="right">Value</th>
                </tr>
              </thead>
              <tbody>
                {Object.entries(activeNode.metrics).map(([k, v]) => (
                  <tr key={k}>
                    <td style={{ color: "#cbd5e1" }}>{k}</td>
                    <td className="right">
                      {typeof v === "number" ? Number(v.toFixed(5)) : String(v)}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </div>
      </div>
    </div>
  );
};
