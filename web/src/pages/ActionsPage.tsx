import React, { useCallback, useState } from "react";
import { Link } from "react-router";
import { runPath } from "../app/paths";
import { usePlugin } from "../app/PluginsContext";
import { useRepo } from "../app/RepoContext";
import { useSession } from "../app/SessionContext";
import { Icon } from "../components/ui/Icon";
import { RunWorkflowDialog } from "../components/ui/RunWorkflowDialog";
import { EmptyState, ErrorState, LoadingState } from "../components/ui/StatusMessage";
import { useResource } from "../core/useResource";

function fmtDuration(seconds?: number | null): string {
  if (seconds === null || seconds === undefined) return "—";
  if (seconds < 1) return `${Math.round(seconds * 1000)} ms`;
  if (seconds < 60) return `${seconds.toFixed(1)} s`;
  const mins = Math.floor(seconds / 60);
  const rem = Math.round(seconds % 60);
  return `${mins}m ${rem}s`;
}

export const ActionsPage: React.FC = () => {
  const { client, session } = useSession();
  const { repo, status, canWrite, defaultBranch, version } = useRepo();
  const { CfdStudyDialog } = usePlugin("openfoam");
  const [dialogOpen, setDialogOpen] = useState(false);

  const loadRuns = useCallback(async () => {
    if (!client.listRuns) return { runs: [] };
    return client.listRuns(repo);
  }, [client, repo, version]);

  const runsRes = useResource(loadRuns, { retainKey: `runs:${repo}`, pollMs: 3000 });
  const runs = runsRes.data?.runs ?? [];
  const workersCap = session?.capabilities?.workers;
  const dockerCap = session?.capabilities?.docker;

  return (
    <div className="page-container gh-page">
      <div className="gh-page-head">
        <div>
          <h1 className="gh-page-title">Actions</h1>
          <p className="gh-page-subtitle">
            {CfdStudyDialog ? "Pipeline executions, CFD studies, and live stage logs." : "Pipeline executions and live stage logs."}
            {dockerCap?.enabled && dockerCap?.available && (
              <> · <span className="pill">Local Docker ready</span></>
            )}
            {workersCap && workersCap.online > 0 && (
              <> · <span className="pill pill-accent">{workersCap.online} remote worker(s) online</span></>
            )}
          </p>
        </div>
        {canWrite && (
          <button
            type="button"
            className="btn btn-primary"
            disabled={!status?.pipeline}
            onClick={() => setDialogOpen(true)}
          >
            <Icon name="play" size={14} />
            <span>Run workflow</span>
          </button>
        )}
      </div>

      {runsRes.error && (
        <ErrorState
          title="Could not load runs"
          message={runsRes.error}
          onRetry={runsRes.reload}
        />
      )}

      {runsRes.loading && !runsRes.data && <LoadingState message="Loading runs…" />}

      {runsRes.data && runs.length === 0 && (
        <EmptyState
          title="No runs recorded yet"
          description={
            status?.pipeline
              ? "Trigger a pipeline workflow to run its stages and gates."
              : CfdStudyDialog
                ? "Add a talos.yaml pipeline configuration or run a CFD study from a 3D model."
                : "Add a talos.yaml pipeline configuration to run workflows."
          }
          action={
            canWrite && status?.pipeline ? (
              <button type="button" className="btn btn-primary" onClick={() => setDialogOpen(true)}>
                <Icon name="play" size={14} />
                <span>Run workflow</span>
              </button>
            ) : undefined
          }
        />
      )}

      {runs.length > 0 && (
        <section className="section-panel">
          <div className="section-panel-head">
            <span className="section-panel-title">Workflow runs ({runs.length})</span>
            {runsRes.refreshing && <span className="muted">Refreshing…</span>}
          </div>
          <div className="table-scroll">
            <table className="data-table mono">
              <thead>
                <tr>
                  <th className="col-fit">State</th>
                  <th>Run</th>
                  <th className="col-fit">Profile</th>
                  <th className="col-fit">Ref</th>
                  <th className="col-fit">Actor</th>
                  <th className="right col-fit">Duration</th>
                  <th className="right col-fit">ATR (AU)</th>
                </tr>
              </thead>
              <tbody>
                {runs.map((run) => (
                  <tr key={run.id}>
                    <td className="col-fit">
                      <span className={`pill run-state-pill state-${run.state}`}>
                        {run.state}
                      </span>
                    </td>
                    <td className="sans-cell">
                      <Link to={runPath(repo, run.id)} className="table-link">
                        {run.title || `${run.kind === "study" ? "Study" : "Pipeline"} · ${run.profile}`}
                      </Link>
                      <span className="muted mono run-id-sub"> {run.id.slice(0, 8)}</span>
                    </td>
                    <td className="col-fit">{run.profile}</td>
                    <td className="col-fit">{run.branch || (run.rev ? run.rev.slice(0, 8) : "working")}</td>
                    <td className="col-fit">{run.actor}</td>
                    <td className="right col-fit">{fmtDuration(run.duration_seconds)}</td>
                    <td className="right col-fit">
                      {typeof run.atr_units === "number" ? run.atr_units.toFixed(4) : "—"}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </section>
      )}

      <RunWorkflowDialog
        open={dialogOpen}
        onClose={() => setDialogOpen(false)}
        defaultRef={defaultBranch}
      />
    </div>
  );
};
