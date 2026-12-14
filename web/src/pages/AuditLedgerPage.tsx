import React, { useEffect, useRef, useState } from "react";
import type { ApiClient, RunEvent } from "../core/api";
import type { AuditPayload } from "../types";

interface AuditLedgerPageProps {
  client: ApiClient;
  repo: string;
  rev?: string;
  canRun: boolean;
  canStart: boolean;
  audit: AuditPayload | null;
  loading: boolean;
  actorFilter: string;
  onActorFilterChange: (actor: string) => void;
  onRefresh: () => void;
}

export const AuditLedgerPage: React.FC<AuditLedgerPageProps> = ({
  client,
  repo,
  rev,
  canRun,
  canStart,
  audit,
  loading,
  actorFilter,
  onActorFilterChange,
  onRefresh,
}) => {
  const [logs, setLogs] = useState<RunEvent[]>([]);
  const [running, setRunning] = useState(false);
  const controller = useRef<AbortController | null>(null);
  useEffect(() => () => controller.current?.abort(), []);

  const handleTriggerRun = async () => {
    if (!canStart || running) return;
    const run = new AbortController();
    controller.current = run;
    setLogs([]);
    setRunning(true);
    try {
      await client.run(repo, "fast", (event) => {
        setLogs((prev) => [...prev.slice(-149), event]);
      }, run.signal, { rev });
      if (!run.signal.aborted) onRefresh();
    } catch (err) {
      if (run.signal.aborted) return;
      setLogs((prev) => [
        ...prev,
        {
          timestamp: new Date().toISOString(),
          level: "error",
          message: err instanceof Error ? err.message : "Run failed",
        },
      ]);
    } finally {
      if (!run.signal.aborted) setRunning(false);
    }
  };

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

      {canRun && (
        <section className="section-panel">
          <div className="section-panel-head">
            <span className="section-panel-title">Live pipeline log stream</span>
            <button
              type="button"
              className="btn btn-sm btn-primary"
              disabled={running || !canStart}
              onClick={handleTriggerRun}
            >
              {running ? "Running pipeline…" : "Run fast pipeline"}
            </button>
          </div>
          <div className="log-terminal">
            {logs.length === 0 ? (
              <div style={{ color: "var(--ink-muted)" }}>
                {canStart ? "Start a pipeline run to see stage events, cache hits, and gate results here."
                  : "A pipeline configuration and a runnable revision are required."}
              </div>
            ) : (
              logs.map((l, idx) => (
                <div
                  key={idx}
                  style={{
                    color:
                      l.level === "error"
                        ? "#f87171"
                        : l.level === "done"
                          ? "#4ade80"
                          : l.level === "stage"
                            ? "#e4e4e7"
                            : "#a1a1aa",
                  }}
                >
                  <span style={{ color: "#52525b" }}>{l.timestamp.slice(11, 19)}</span> [{l.level}]{" "}
                  {l.message}
                </div>
              ))
            )}
          </div>
        </section>
      )}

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
                    <td className="col-fit">{e.stage}</td>
                    <td style={{ color: "var(--ink-secondary)" }}>
                      {e.solver} {e.solver_version}
                    </td>
                    <td>
                      <span className={`pill ${e.actor_type === "agent" ? "pill-accent" : ""}`}>
                        {e.actor_type}
                      </span>{" "}
                      <span style={{ color: "var(--ink-muted)", marginLeft: 4 }}>{e.actor_id}</span>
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
