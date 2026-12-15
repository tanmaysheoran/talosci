import React, { useCallback } from "react";
import { useSession } from "../app/SessionContext";
import { appRoot } from "../core/api";
import { useResource } from "../core/useResource";
import { Account } from "../viewers/account/Account";

interface WorkerNode {
  id: string;
  name: string;
  owner: string;
  executor: string;
  tags: string[];
  cpus: number;
  memory_gb: number;
  active_run_id: string | null;
  last_seen_at: string;
  online: boolean;
}

export const AccountSettingsPage: React.FC = () => {
  const { client, session, staticDemo } = useSession();

  const loadWorkers = useCallback(async () => {
    const resp = await fetch(new URL("api/workers", appRoot()).toString());
    if (!resp.ok) return { workers: [] as WorkerNode[] };
    return (await resp.json()) as { workers: WorkerNode[] };
  }, []);

  const workersRes = useResource(!staticDemo ? loadWorkers : null, { pollMs: 5000 });
  const workers = workersRes.data?.workers ?? [];

  return (
    <div className="gh-page">
      <div className="page-container gh-page-head">
        <div>
          <h1 className="gh-page-title">Account &amp; server settings</h1>
          <p className="gh-page-subtitle">Manage personal access tokens, compute workers, users, and ATR compute quotas.</p>
        </div>
      </div>

      {!staticDemo && (
        <div className="page-container">
          <section className="section-panel pr-card-pad">
            <div className="section-panel-head">
              <span className="section-panel-title">
                Remote compute workers ({workers.filter((w) => w.online).length} online / {workers.length} registered)
              </span>
            </div>
            {workers.length === 0 ? (
              <p className="muted">
                No remote workers registered. Connect a lab workstation or Slurm HPC node with{" "}
                <code>talos worker start --server &lt;url&gt; --executor docker|slurm</code>.
              </p>
            ) : (
              <div className="table-scroll">
                <table className="data-table mono">
                  <thead>
                    <tr>
                      <th className="col-fit">Status</th>
                      <th>Worker</th>
                      <th className="col-fit">Executor</th>
                      <th className="col-fit">Capacity</th>
                      <th className="col-fit">Active run</th>
                      <th className="col-fit">Last heartbeat</th>
                    </tr>
                  </thead>
                  <tbody>
                    {workers.map((w) => (
                      <tr key={w.id}>
                        <td className="col-fit">
                          <span className={`pill run-state-pill ${w.online ? "state-completed" : "state-interrupted"}`}>
                            {w.online ? "online" : "offline"}
                          </span>
                        </td>
                        <td>
                          <strong>{w.name}</strong> <span className="muted">({w.id})</span>
                        </td>
                        <td className="col-fit">{w.executor}</td>
                        <td className="col-fit">{w.cpus} CPU · {w.memory_gb} GB</td>
                        <td className="col-fit">{w.active_run_id ? w.active_run_id.slice(0, 10) : "idle"}</td>
                        <td className="col-fit">{w.last_seen_at.slice(0, 19).replace("T", " ")}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
          </section>
        </div>
      )}

      <Account client={client} session={session} />
    </div>
  );
};
