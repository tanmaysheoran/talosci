import React from "react";
import type { SnapshotsPayload } from "../types";

interface BranchesPageProps {
  data: SnapshotsPayload | null;
  loading: boolean;
  baseRef: string;
  headRef: string;
  onSelectCompare: (base: string, head: string) => void;
}

export const BranchesPage: React.FC<BranchesPageProps> = ({
  data,
  loading,
  baseRef,
  headRef,
  onSelectCompare,
}) => {
  if (!data) {
    return (
      <div className="page-container">
        <section className="section-panel">
          <div className="section-panel-head">
            <span style={{ display: "inline-flex", alignItems: "center", gap: 8 }}>
              <span className="spinner" />
              <span className="section-panel-title">Loading branches and snapshots…</span>
            </span>
          </div>
          <div style={{ padding: 16, display: "flex", flexDirection: "column", gap: 10 }}>
            <span className="skeleton" style={{ height: 32, width: "100%" }} />
            <span className="skeleton" style={{ height: 32, width: "92%" }} />
            <span className="skeleton" style={{ height: 32, width: "86%" }} />
          </div>
        </section>
      </div>
    );
  }

  return (
    <div className={`page-container surface-updatable ${loading ? "is-loading" : ""}`}>
      <section className="section-panel">
        <div className="section-panel-head">
          <span className="section-panel-title">Branches ({data.branches.length})</span>
          <span style={{ fontSize: 12, color: "var(--ink-muted)" }}>
            Assign base or head to compare any two branches in the 3D viewport
          </span>
        </div>

        <div className="branch-list">
          {data.branches.map((b) => (
            <div key={b.name} className="branch-row">
              <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                <span className="mono" style={{ fontWeight: 600, color: "var(--ink-primary)" }}>
                  {b.is_current && (
                    <span className="status-dot pass" style={{ marginRight: 7 }} />
                  )}
                  {b.name}
                </span>
                <span className="mono" style={{ fontSize: 11.5, color: "var(--ink-muted)" }}>
                  {b.target.slice(0, 10)}
                </span>
              </div>
              <div style={{ display: "flex", gap: 6 }}>
                <button
                  type="button"
                  className={`btn btn-sm ${baseRef === b.name ? "is-active" : ""}`}
                  onClick={() => onSelectCompare(b.name, headRef)}
                >
                  Set base
                </button>
                <button
                  type="button"
                  className={`btn btn-sm ${headRef === b.name ? "is-active" : ""}`}
                  onClick={() => onSelectCompare(baseRef, b.name)}
                >
                  Set head
                </button>
              </div>
            </div>
          ))}
        </div>
      </section>

      <section className="section-panel">
        <div className="section-panel-head">
          <span className="section-panel-title">Snapshot history ({data.snapshots.length})</span>
        </div>
        <div style={{ overflowX: "auto" }}>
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
                const gState = gs.failed > 0 ? "fail" : gs.warned > 0 ? "warn" : "pass";
                return (
                  <tr key={s.id}>
                    <td style={{ fontWeight: 600, color: "var(--ink-primary)" }}>
                      {s.id.slice(0, 12)}
                      {s.tags.length > 0 && (
                        <span className="pill" style={{ marginLeft: 8 }}>
                          {s.tags.join(", ")}
                        </span>
                      )}
                    </td>
                    <td style={{ fontFamily: "var(--font-sans)", color: "var(--ink-primary)" }}>
                      {s.message}
                    </td>
                    <td>
                      <span
                        className={`pill ${s.actor_type === "agent" ? "pill-accent" : ""}`}
                      >
                        {s.actor_type}
                      </span>{" "}
                      <span style={{ color: "var(--ink-muted)", marginLeft: 4 }}>{s.author}</span>
                    </td>
                    <td>
                      <span
                        className={`pill ${
                          gState === "fail"
                            ? "pill-fail"
                            : gState === "warn"
                              ? "pill-warn"
                              : "pill-pass"
                        }`}
                      >
                        <span className={`status-dot ${gState}`} />
                        {gs.passed}P · {gs.warned}W · {gs.failed}F
                      </span>
                    </td>
                    <td className="right">{s.derivation_count}</td>
                    <td style={{ color: "var(--ink-muted)", fontSize: 11.5 }}>{s.timestamp}</td>
                    <td className="right">
                      <div style={{ display: "inline-flex", gap: 6 }}>
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() => onSelectCompare(s.id, headRef)}
                        >
                          Base
                        </button>
                        <button
                          type="button"
                          className="btn btn-sm"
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
      </section>
    </div>
  );
};
