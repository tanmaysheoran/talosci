import React from "react";
import type { SnapshotsPayload } from "../types";

interface BranchesPageProps {
  data: SnapshotsPayload | null;
  baseRef: string;
  headRef: string;
  onSelectCompare: (base: string, head: string) => void;
}

export const BranchesPage: React.FC<BranchesPageProps> = ({
  data,
  baseRef,
  headRef,
  onSelectCompare,
}) => {
  if (!data) {
    return (
      <div className="card">
        <div className="card-body">Loading snapshot DAG…</div>
      </div>
    );
  }

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      <div className="card">
        <div className="card-header">
          <span className="card-title">Branches ({data.branches.length})</span>
          <span className="mono" style={{ fontSize: 11.5, color: "#94a3b8" }}>
            Click Set Base / Set Head to compare any two branches in the 3D Diff View
          </span>
        </div>
        <div className="card-body" style={{ display: "flex", flexWrap: "wrap", gap: 10 }}>
          {data.branches.map((b) => (
            <div
              key={b.name}
              className="kpi-tile"
              style={{
                minWidth: 230,
                display: "flex",
                flexDirection: "column",
                gap: 8,
                borderColor: b.is_current ? "rgba(56,189,248,0.45)" : undefined,
              }}
            >
              <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                <strong className="mono" style={{ color: b.is_current ? "#38bdf8" : "#f1f5f9" }}>
                  {b.is_current ? "● " : ""}
                  {b.name}
                </strong>
                <span className="mono" style={{ fontSize: 11, color: "#64748b" }}>
                  {b.target.slice(0, 10)}
                </span>
              </div>
              <div style={{ display: "flex", gap: 6 }}>
                <button
                  type="button"
                  className={`btn btn-xs ${baseRef === b.name ? "active" : ""}`}
                  onClick={() => onSelectCompare(b.name, headRef)}
                >
                  Set Base
                </button>
                <button
                  type="button"
                  className={`btn btn-xs ${headRef === b.name ? "active" : ""}`}
                  onClick={() => onSelectCompare(baseRef, b.name)}
                >
                  Set Head
                </button>
              </div>
            </div>
          ))}
        </div>
      </div>

      <div className="card">
        <div className="card-header">
          <span className="card-title">Snapshot History ({data.snapshots.length})</span>
        </div>
        <div className="card-body" style={{ overflowX: "auto" }}>
          <table className="data-table mono">
            <thead>
              <tr>
                <th>Snapshot</th>
                <th>Message</th>
                <th>Actor</th>
                <th>Gates</th>
                <th className="right">Derivations</th>
                <th>Timestamp</th>
                <th className="right">Compare</th>
              </tr>
            </thead>
            <tbody>
              {data.snapshots.map((s) => {
                const gs = s.gate_summary;
                return (
                  <tr key={s.id}>
                    <td style={{ color: "#7dd3fc", fontWeight: 600 }}>
                      {s.id.slice(0, 12)}
                      {s.tags.length > 0 && (
                        <span className="badge badge-warn" style={{ marginLeft: 6 }}>
                          {s.tags.join(", ")}
                        </span>
                      )}
                    </td>
                    <td style={{ fontFamily: "var(--font-sans)", color: "#e2e8f0" }}>
                      {s.message}
                    </td>
                    <td>
                      <span
                        className={`badge ${
                          s.actor_type === "agent"
                            ? "badge-agent"
                            : s.actor_type === "ci"
                              ? "badge-info"
                              : "badge-neutral"
                        }`}
                      >
                        {s.actor_type.toUpperCase()}
                      </span>{" "}
                      <span style={{ color: "#94a3b8" }}>{s.author}</span>
                    </td>
                    <td>
                      <span
                        className={`badge ${
                          gs.failed > 0
                            ? "badge-fail"
                            : gs.warned > 0
                              ? "badge-warn"
                              : "badge-pass"
                        }`}
                      >
                        {gs.passed}P / {gs.warned}W / {gs.failed}F
                      </span>
                    </td>
                    <td className="right">{s.derivation_count}</td>
                    <td style={{ color: "#64748b", fontSize: 11.5 }}>{s.timestamp}</td>
                    <td className="right">
                      <div style={{ display: "inline-flex", gap: 5 }}>
                        <button
                          type="button"
                          className="btn btn-xs"
                          onClick={() => onSelectCompare(s.id, headRef)}
                        >
                          Base
                        </button>
                        <button
                          type="button"
                          className="btn btn-xs"
                          onClick={() => onSelectCompare(baseRef, s.id)}
                        >
                          Head
                        </button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
};
