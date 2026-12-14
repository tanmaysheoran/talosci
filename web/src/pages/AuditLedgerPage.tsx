import React, { useEffect, useState } from "react";
import { getIsStaticMode, triggerPipelineRun } from "../api";
import type { AuditPayload } from "../types";

interface AuditLedgerPageProps {
  audit: AuditPayload | null;
  actorFilter: string;
  onActorFilterChange: (actor: string) => void;
  onRefresh: () => void;
}

interface LogEvent {
  timestamp: string;
  level: string;
  message: string;
}

export const AuditLedgerPage: React.FC<AuditLedgerPageProps> = ({
  audit,
  actorFilter,
  onActorFilterChange,
  onRefresh,
}) => {
  const [logs, setLogs] = useState<LogEvent[]>([]);
  const [running, setRunning] = useState(false);
  const [wsConnected, setWsConnected] = useState(false);
  const staticMode = getIsStaticMode();

  useEffect(() => {
    if (staticMode) return;
    const proto = window.location.protocol === "https:" ? "wss:" : "ws:";
    const ws = new WebSocket(`${proto}//${window.location.host}/ws/logs`);
    ws.onopen = () => setWsConnected(true);
    ws.onclose = () => setWsConnected(false);
    ws.onmessage = (ev) => {
      try {
        const parsed = JSON.parse(ev.data) as LogEvent;
        setLogs((prev) => [...prev.slice(-149), parsed]);
      } catch {
        // ignore
      }
    };
    return () => ws.close();
  }, [staticMode]);

  const handleTriggerRun = async () => {
    setRunning(true);
    try {
      await triggerPipelineRun("fast");
      onRefresh();
    } catch (err) {
      setLogs((prev) => [
        ...prev,
        {
          timestamp: new Date().toISOString(),
          level: "error",
          message: err instanceof Error ? err.message : "Run failed",
        },
      ]);
    } finally {
      setRunning(false);
    }
  };

  if (!audit) {
    return (
      <div className="card">
        <div className="card-body">Loading ATR compute ledger…</div>
      </div>
    );
  }

  const utilPct = Math.min(100, audit.monthly_utilization_pct);

  return (
    <div style={{ display: "flex", flexDirection: "column", gap: 16 }}>
      {/* ATR Budget & Attribution Strip */}
      <div className="two-col">
        <div className="card">
          <div className="card-header">
            <span className="card-title">FIA ATR Compute Budget &amp; Guardrails</span>
            <span className="badge badge-info mono">
              {audit.total_atr_units.toFixed(4)} / {audit.budgets.monthly_atr_cap.toFixed(1)} AU
            </span>
          </div>
          <div className="card-body">
            <div className="budget-bar-track">
              <div className="budget-bar-fill" style={{ width: `${Math.max(utilPct, 1.5)}%` }} />
            </div>
            <div className="kpi-grid" style={{ marginTop: 12 }}>
              <div className="kpi-tile">
                <div className="kpi-label">Monthly Utilization</div>
                <div className="kpi-value mono">{audit.monthly_utilization_pct.toFixed(2)}%</div>
                <div className="kpi-sub mono">{audit.total_derivations} derivations recorded</div>
              </div>
              <div className="kpi-tile">
                <div className="kpi-label">AI Agent Hard Cap</div>
                <div className="kpi-value mono">{audit.budgets.agent_max_atr_units.toFixed(2)} AU</div>
                <div className="kpi-sub mono">
                  Run cap: {audit.budgets.run_max_atr_units.toFixed(2)} AU
                </div>
              </div>
            </div>
          </div>
        </div>

        <div className="card">
          <div className="card-header">
            <span className="card-title">Compute Attribution (Human / CI / AI Agent)</span>
          </div>
          <div className="card-body">
            <div style={{ display: "grid", gridTemplateColumns: "repeat(3, 1fr)", gap: 10 }}>
              {(["human", "ci", "agent"] as const).map((at) => {
                const stats = audit.by_actor[at] ?? { count: 0, atr_units: 0, wall_seconds: 0 };
                return (
                  <div key={at} className="kpi-tile">
                    <div className="kpi-label">{at.toUpperCase()}</div>
                    <div className="kpi-value mono">{stats.count}</div>
                    <div className="kpi-sub mono">
                      {stats.atr_units.toFixed(4)} AU · {stats.wall_seconds.toFixed(2)}s
                    </div>
                  </div>
                );
              })}
            </div>
          </div>
        </div>
      </div>

      {/* Live WebSocket Pipeline Log Stream (live mode) */}
      {!staticMode && (
        <div className="card">
          <div className="card-header">
            <span className="card-title">Live Pipeline Execution Stream (WebSocket)</span>
            <div style={{ display: "flex", alignItems: "center", gap: 8 }}>
              <span className={`badge ${wsConnected ? "badge-pass" : "badge-neutral"}`}>
                {wsConnected ? "WS LIVE" : "DISCONNECTED"}
              </span>
              <button
                type="button"
                className="btn btn-xs btn-primary"
                disabled={running}
                onClick={handleTriggerRun}
              >
                {running ? "Running DAG…" : "Run Fast Pipeline"}
              </button>
            </div>
          </div>
          <div className="card-body">
            <div className="log-box">
              {logs.length === 0 ? (
                <div style={{ color: "#64748b" }}>
                  Connected to /ws/logs. Click &ldquo;Run Fast Pipeline&rdquo; or run `talos run` to stream stage timings &amp; cache hits.
                </div>
              ) : (
                logs.map((l, idx) => (
                  <div
                    key={idx}
                    style={{
                      color:
                        l.level === "error"
                          ? "#fca5a5"
                          : l.level === "done"
                            ? "#6ee7b7"
                            : l.level === "stage"
                              ? "#7dd3fc"
                              : "#cbd5e1",
                    }}
                  >
                    <span style={{ color: "#475569" }}>{l.timestamp.slice(11, 19)}</span> [{l.level}]{" "}
                    {l.message}
                  </div>
                ))
              )}
            </div>
          </div>
        </div>
      )}

      {/* Cryptographic Derivation Ledger Table */}
      <div className="card">
        <div className="card-header">
          <span className="card-title">Derivation Compute Receipts ({audit.entries.length})</span>
          <div style={{ display: "flex", gap: 5 }}>
            {["", "human", "ci", "agent"].map((f) => (
              <button
                key={f || "all"}
                type="button"
                className={`btn btn-xs ${actorFilter === f ? "active" : ""}`}
                onClick={() => onActorFilterChange(f)}
              >
                {f ? f.toUpperCase() : "All"}
              </button>
            ))}
          </div>
        </div>
        <div className="card-body" style={{ overflowX: "auto" }}>
          <table className="data-table mono">
            <thead>
              <tr>
                <th>Derivation</th>
                <th>Stage</th>
                <th>Solver</th>
                <th>Actor</th>
                <th className="right">Wall (ms)</th>
                <th className="right">ATR (AU)</th>
                <th>Timestamp</th>
              </tr>
            </thead>
            <tbody>
              {audit.entries.map((e) => (
                <tr key={e.derivation_id}>
                  <td style={{ color: "#7dd3fc" }}>{e.derivation_id.slice(0, 12)}</td>
                  <td style={{ fontWeight: 600 }}>{e.stage}</td>
                  <td style={{ color: "#94a3b8" }}>
                    {e.solver} {e.solver_version}
                  </td>
                  <td>
                    <span
                      className={`badge ${
                        e.actor_type === "agent"
                          ? "badge-agent"
                          : e.actor_type === "ci"
                            ? "badge-info"
                            : "badge-neutral"
                      }`}
                    >
                      {e.actor_type.toUpperCase()}
                    </span>{" "}
                    <span style={{ color: "#94a3b8" }}>{e.actor_id}</span>
                  </td>
                  <td className="right">{(e.wall_seconds * 1000).toFixed(1)}</td>
                  <td className="right">{e.atr_units.toFixed(4)}</td>
                  <td style={{ color: "#64748b", fontSize: 11.5 }}>{e.created_at ?? "—"}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      </div>
    </div>
  );
};
