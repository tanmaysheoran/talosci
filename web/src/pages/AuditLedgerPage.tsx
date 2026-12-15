import React from "react";
import { parseAuthor } from "../core/author";
import { humanizeStage } from "../core/formatLabel";
import type { AuditPayload } from "../types";

export interface AuditLedgerPageProps {
  audit: AuditPayload | null;
  loading: boolean;
  actorFilter: string;
  onActorFilterChange: (actor: string) => void;
}

export const AuditLedgerPage: React.FC<AuditLedgerPageProps> = ({
  audit,
  loading,
  actorFilter,
  onActorFilterChange,
}) => {

  if (!audit) {
    return (
      <div className="page-container">
        <section className="section-panel">
          <div className="section-panel-head">
            <span style={{ display: "inline-flex", alignItems: "center", gap: 8 }}>
              <span className="spinner" />
              <span className="section-panel-title">Loading compute budget &amp; receipts…</span>
            </span>
          </div>
          <div style={{ padding: 16, display: "flex", flexDirection: "column", gap: 10 }}>
            <span className="skeleton" style={{ height: 24, width: "60%" }} />
            <span className="skeleton" style={{ height: 34, width: "100%" }} />
            <span className="skeleton" style={{ height: 34, width: "95%" }} />
          </div>
        </section>
      </div>
    );
  }

  const utilPct = Math.min(100, audit.monthly_utilization_pct);

  return (
    <div className={`page-container surface-updatable ${loading ? "is-loading" : ""}`}>
      <div className="two-col-grid">
        <section className="section-panel">
          <div className="section-panel-head">
            <span className="section-panel-title">ATR compute budget</span>
            <span className="mono" style={{ fontSize: 12, color: "var(--ink-secondary)" }}>
              {audit.total_atr_units.toFixed(4)} / {audit.budgets.monthly_atr_cap.toFixed(1)} AU
            </span>
          </div>
          <div style={{ padding: "14px 16px" }}>
            <div className="budget-track">
              <div className="budget-fill" style={{ width: `${Math.max(utilPct, 1.5)}%` }} />
            </div>
          </div>
          <div className="metric-grid" style={{ borderTop: "1px solid var(--hairline)", borderBottom: 0 }}>
            <div className="metric-cell">
              <div className="metric-label">Monthly utilization</div>
              <div className="metric-value">{audit.monthly_utilization_pct.toFixed(2)}%</div>
              <div className="metric-delta">{audit.total_derivations} derivations recorded</div>
            </div>
            <div className="metric-cell">
              <div className="metric-label">Agent hard cap</div>
              <div className="metric-value">{audit.budgets.agent_max_atr_units.toFixed(2)} AU</div>
              <div className="metric-delta">
                Run limit {audit.budgets.run_max_atr_units.toFixed(2)} AU
              </div>
            </div>
          </div>
        </section>

        <section className="section-panel" style={{ display: "flex", flexDirection: "column" }}>
          <div className="section-panel-head">
            <span className="section-panel-title">Compute attribution</span>
            <span className="mono" style={{ fontSize: 12, color: "var(--ink-muted)" }}>
              {audit.total_wall_seconds.toFixed(2)} s total wall time
            </span>
          </div>
          <div className="actor-strip">
            {(["human", "ci", "agent"] as const).map((at) => {
              const stats = audit.by_actor[at] ?? { count: 0, atr_units: 0, wall_seconds: 0 };
              return (
                <div key={at} className="actor-col">
                  <div className="metric-label">
                    {at === "ci" ? "CI runner" : at === "agent" ? "AI agent" : "Human"}
                  </div>
                  <div className="metric-value">{stats.count}</div>
                  <div className="metric-delta">
                    {stats.atr_units.toFixed(4)} AU · {stats.wall_seconds.toFixed(2)} s
                  </div>
                </div>
              );
            })}
          </div>
        </section>
      </div>

      <section className="section-panel">
        <div className="section-panel-head">
          <span className="section-panel-title">Derivation receipts ({audit.entries.length})</span>
          <div className="cad-seg-bar">
            {(
              [
                ["", "All"],
                ["human", "Human"],
                ["ci", "CI"],
                ["agent", "Agent"],
              ] as const
            ).map(([f, label]) => (
              <button
                key={f || "all"}
                type="button"
                className={`cad-seg-btn ${actorFilter === f ? "is-active" : ""}`}
                onClick={() => onActorFilterChange(f)}
              >
                {label}
              </button>
            ))}
          </div>
        </div>
        <div className="table-scroll">
          <table className="data-table mono">
            <thead>
              <tr>
                <th className="col-fit">Derivation</th>
                <th className="col-fit">Stage</th>
                <th>Solver</th>
                <th>Actor</th>
                <th className="right col-fit">Wall (ms)</th>
                <th className="right col-fit">ATR (AU)</th>
                <th className="col-fit">Timestamp</th>
              </tr>
            </thead>
            <tbody>
              {audit.entries.map((e) => {
                const stamp = e.created_at && e.created_at.length >= 19 && e.created_at[10] === "T"
                  ? e.created_at.slice(0, 19).replace("T", " ")
                  : e.created_at ?? "—";
                return (
                  <tr key={e.derivation_id}>
                    <td className="col-fit" style={{ color: "var(--ink-primary)", fontWeight: 500 }}>
                      {e.derivation_id.slice(0, 12)}
                    </td>
                    <td className="col-fit" title={e.stage}>{humanizeStage(e.stage)}</td>
                    <td style={{ color: "var(--ink-secondary)" }}>
                      {e.solver} {e.solver_version}
                    </td>
                    <td>
                      {(() => {
                        const actor = parseAuthor(e.actor_id);
                        return (
                          <>
                            <span className={`pill ${e.actor_type === "agent" ? "pill-accent" : ""}`}>
                              {e.actor_type}
                            </span>{" "}
                            <span
                              title={actor.email ?? undefined}
                              style={{ color: "var(--ink-muted)", marginLeft: 4 }}
                            >
                              {actor.name}
                            </span>
                          </>
                        );
                      })()}
                    </td>
                    <td className="right col-fit">{(e.wall_seconds * 1000).toFixed(1)}</td>
                    <td className="right col-fit">{e.atr_units.toFixed(4)}</td>
                    <td className="col-fit" title={e.created_at ?? undefined} style={{ color: "var(--ink-muted)", fontSize: 11.5 }}>{stamp}</td>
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
