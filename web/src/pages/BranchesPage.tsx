import React from "react";
import type { SnapshotsPayload } from "../types";
import { GateSummaryStatus } from "../components/diff/GateStatus";

interface BranchesPageProps {
  data: SnapshotsPayload | null;
  loading: boolean;
  baseRef: string;
  headRef: string;
  onSelectCompare?: (base: string, head: string) => void;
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
          {onSelectCompare && <span style={{ fontSize: 12, color: "var(--ink-muted)" }}>
            Assign base or head to compare any two branches in the 3D viewport
          </span>}
        </div>

        <div className="branch-list">
          {data.branches.map((b) => (
            <div key={b.name} className="branch-row">
              <div style={{ display: "flex", justifyContent: "space-between", alignItems: "center" }}>
                <span className="mono" style={{ fontWeight: 600, color: "var(--ink-primary)" }}>
                  {b.name}
                  {b.is_current && <small className="branch-current">current</small>}
                </span>
                <span className="mono" style={{ fontSize: 11.5, color: "var(--ink-muted)" }}>
                  {b.target.slice(0, 10)}
                </span>
              </div>
              {onSelectCompare && <div style={{ display: "flex", gap: 6 }}>
                <button
                  type="button"
                  className={`btn btn-sm ${baseRef === b.name ? "is-active" : ""}`}
                  onClick={() => onSelectCompare(b.name, headRef || b.name)}
                >
                  Set base
                </button>
                <button
                  type="button"
                  className={`btn btn-sm ${headRef === b.name ? "is-active" : ""}`}
                  onClick={() => onSelectCompare(baseRef || b.name, b.name)}
                >
                  Set head
                </button>
              </div>}
            </div>
          ))}
        </div>
      </section>

      <section className="section-panel">
        <div className="section-panel-head">
          <span className="section-panel-title">Snapshot history ({data.snapshots.length})</span>
        </div>
        <div className="table-scroll">
          <table className="data-table mono">
            <thead>
              <tr>
                <th className="col-fit">Snapshot</th>
                <th>Message</th>
                <th className="col-fit">Actor</th>
                <th className="col-fit">Gates</th>
                <th className="right col-fit">Derivations</th>
                <th className="col-fit">Timestamp</th>
                {onSelectCompare && <th className="right col-fit">Compare</th>}
              </tr>
            </thead>
            <tbody>
              {data.snapshots.map((s) => {
                const stamp = s.timestamp.length >= 16 && s.timestamp[10] === "T"
                  ? s.timestamp.slice(0, 16).replace("T", " ")
                  : s.timestamp;
                return (
                  <tr key={s.id}>
                    <td className="col-fit" style={{ fontWeight: 600, color: "var(--ink-primary)" }}>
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
                    <td className="col-fit">
                      <span
                        className={`pill ${s.actor_type === "agent" ? "pill-accent" : ""}`}
                      >
                        {s.actor_type}
                      </span>{" "}
                      <span style={{ color: "var(--ink-muted)", marginLeft: 4 }}>{s.author}</span>
                    </td>
                    <td className="col-fit">
                      <GateSummaryStatus summary={s.gate_summary} />
                    </td>
                    <td className="right col-fit">{s.derivation_count}</td>
                    <td className="col-fit" title={s.timestamp} style={{ color: "var(--ink-muted)", fontSize: 11.5 }}>{stamp}</td>
                    {onSelectCompare && <td className="right col-fit">
                      <div style={{ display: "inline-flex", gap: 6 }}>
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() => onSelectCompare(s.id, headRef || s.id)}
                        >
                          Base
                        </button>
                        <button
                          type="button"
                          className="btn btn-sm"
                          onClick={() => onSelectCompare(baseRef || s.id, s.id)}
                        >
                          Head
                        </button>
                      </div>
                    </td>}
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
