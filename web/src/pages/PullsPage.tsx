import React, { useCallback } from "react";
import { useSearchParams } from "react-router";
import { useRepo } from "../app/RepoContext";
import { useSession } from "../app/SessionContext";
import { Icon } from "../components/ui/Icon";
import { EmptyState, ErrorState, LoadingState } from "../components/ui/StatusMessage";
import { useResource } from "../core/useResource";
import { NewPullDialog } from "./lists/NewPullDialog";
import { PullTable } from "./lists/PullTable";
import type { PullSummary } from "../core/actions/pullActions";

export type { PullSummary } from "../core/actions/pullActions";

export const PullsPage: React.FC = () => {
  const { client, staticDemo } = useSession();
  const { repo, canWrite, version } = useRepo();
  const [searchParams, setSearchParams] = useSearchParams();
  const stateFilter = searchParams.get("state") || "open";
  const canCreate = canWrite && !staticDemo && Boolean(client.mutate);

  const loadPulls = useCallback(async () => {
    if (!client.repoData) throw new Error("Pull requests are unavailable in static demo mode.");
    return client.repoData<{ pulls: PullSummary[]; open_count: number }>(repo, "pulls", {
      state: stateFilter,
    });
  }, [client, repo, stateFilter, version]);

  const res = useResource(loadPulls, `pulls:${repo}:${stateFilter}`);
  const pulls = res.data?.pulls ?? [];

  function setCreating(creating: boolean) {
    setSearchParams((current) => {
      const next = new URLSearchParams(current);
      for (const name of ["new", "source", "target"]) next.delete(name);
      if (creating) next.set("new", "1");
      return next;
    }, { replace: true });
  }

  return (
    <div className="page-container gh-page">
      <div className="gh-page-head">
        <div>
          <h1 className="gh-page-title">Pull requests</h1>
        </div>
        <div className="gh-page-actions">
          <div className="cad-seg-bar" role="group" aria-label="Pull request filter">
            {(["open", "merged", "closed", "all"] as const).map((st) => (
              <button
                key={st}
                type="button"
                className={`cad-seg-btn ${stateFilter === st ? "is-active" : ""}`}
                onClick={() => setSearchParams(st === "open" ? {} : { state: st })}
              >
                {st}
              </button>
            ))}
          </div>
          {canCreate && (
            <button type="button" className="btn btn-primary" onClick={() => setCreating(true)}>
              <Icon name="plus" size={14} />
              <span>New pull request</span>
            </button>
          )}
        </div>
      </div>

      {res.error && (
        <ErrorState title="Failed to load pull requests" message={res.error} onRetry={res.reload} />
      )}

      {res.loading && !res.data ? (
        <LoadingState message="Loading pull requests…" />
      ) : pulls.length === 0 ? (
        <EmptyState
          title={`No ${stateFilter === "all" ? "" : stateFilter + " "}pull requests`}
          description="Open a pull request from a feature or study branch to review diffs, pin 3D comments, and enforce approval gates."
        />
      ) : (
        <PullTable pulls={pulls} showState={stateFilter === "all"} />
      )}

      <NewPullDialog
        open={canCreate && Boolean(searchParams.get("new"))}
        source={searchParams.get("source") ?? ""}
        target={searchParams.get("target") ?? ""}
        onClose={() => setCreating(false)}
      />
    </div>
  );
};
