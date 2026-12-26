import React, { useCallback, useRef, useState } from "react";
import { usePlugin } from "../app/PluginsContext";
import { useRepo } from "../app/RepoContext";
import { useSession } from "../app/SessionContext";
import { Icon } from "../components/ui/Icon";
import { RunWorkflowDialog } from "../components/ui/RunWorkflowDialog";
import { EmptyState, ErrorState, LoadingState } from "../components/ui/StatusMessage";
import { RUN_STATES } from "../core/actions/runActions";
import type { RunRecord } from "../core/api";
import { useShortcut } from "../core/shortcuts";
import { useResource } from "../core/useResource";
import { filterRuns } from "./lists/columns";
import { RunTable } from "./lists/RunTable";

export const ActionsPage: React.FC = () => {
  const { client, session } = useSession();
  const { repo, status, canWrite, defaultBranch, version } = useRepo();
  const { CfdStudyDialog } = usePlugin("openfoam");
  const [dialog, setDialog] = useState<{ profile?: string; rev?: string } | null>(null);
  const [stateFilter, setStateFilter] = useState("");
  const [filter, setFilter] = useState("");
  const filterInput = useRef<HTMLInputElement>(null);
  useShortcut("/", "Filter runs", () => filterInput.current?.focus());

  const loadRuns = useCallback(async () => {
    if (!client.listRuns) return { runs: [] };
    return client.listRuns(repo);
  }, [client, repo, version]);

  const runsRes = useResource(loadRuns, { retainKey: `runs:${repo}`, pollMs: 3000 });
  const runs = runsRes.data?.runs ?? [];
  const shown = filterRuns(runs, stateFilter, filter);
  const workersCap = session?.capabilities?.workers;
  const dockerCap = session?.capabilities?.docker;

  return (
    <div className="page-container gh-page">
      <div className="gh-page-head">
        <div>
          <h1 className="gh-page-title">Actions</h1>
          {(Boolean(dockerCap?.enabled && dockerCap?.available) || Boolean(workersCap && workersCap.online > 0)) && (
            <p className="gh-page-subtitle">
              {dockerCap?.enabled && dockerCap?.available && <span className="pill">Local Docker ready</span>}{" "}
              {workersCap && workersCap.online > 0 && (
                <span className="pill pill-accent">{workersCap.online} remote worker(s) online</span>
              )}
            </p>
          )}
        </div>
        {canWrite && (
          <button
            type="button"
            className="btn btn-primary"
            disabled={!status?.pipeline}
            onClick={() => setDialog({})}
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
              <button type="button" className="btn btn-primary" onClick={() => setDialog({})}>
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
            <span className="section-panel-title">
              Workflow runs ({shown.length === runs.length ? runs.length : `${shown.length} of ${runs.length}`})
            </span>
            {runsRes.refreshing && <span className="muted">Refreshing…</span>}
            <div className="gh-page-actions list-toolbar">
              <select
                className="ref-select"
                aria-label="Filter by state"
                value={stateFilter}
                onChange={(event) => setStateFilter(event.target.value)}
              >
                <option value="">All states</option>
                {RUN_STATES.map((state) => <option key={state} value={state}>{state}</option>)}
              </select>
              <input
                ref={filterInput}
                type="search"
                className="gh-filter-input"
                placeholder="Filter runs…"
                aria-label="Filter runs"
                value={filter}
                onChange={(event) => setFilter(event.target.value)}
              />
            </div>
          </div>
          <RunTable
            runs={shown}
            onRunAgain={(run: RunRecord) => setDialog({ profile: run.profile, rev: run.rev || run.branch || undefined })}
            onChanged={runsRes.reload}
          />
        </section>
      )}

      <RunWorkflowDialog
        open={dialog !== null}
        onClose={() => setDialog(null)}
        defaultRef={dialog?.rev ?? defaultBranch}
        initialProfile={dialog?.profile}
      />
    </div>
  );
};
