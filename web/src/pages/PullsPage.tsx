import React, { useCallback, useState, type FormEvent } from "react";
import { Link, useNavigate, useSearchParams } from "react-router";
import { pullDetailPath, runPath } from "../app/paths";
import { useRepo } from "../app/RepoContext";
import { useSession } from "../app/SessionContext";
import { Dialog } from "../components/ui/Dialog";
import { Icon } from "../components/ui/Icon";
import { EmptyState, ErrorState, LoadingState } from "../components/ui/StatusMessage";
import { useResource } from "../core/useResource";
import { Timestamp } from "../components/ui/Timestamp";

export interface PullSummary {
  number: number;
  title: string;
  description: string;
  source_branch: string;
  target_branch: string;
  author: string;
  state: "open" | "closed" | "merged";
  head_snapshot: string | null;
  base_snapshot: string | null;
  latest_run_id: string | null;
  latest_run?: { id: string; state: string; passed?: boolean | null } | null;
  created_at: string;
  updated_at: string;
  merged_at?: string | null;
  merged_by?: string | null;
  review_summary: {
    approvals: string[];
    approval_count: number;
    changes_requested: string[];
    review_count: number;
  };
  mergeable: boolean;
  blockers: string[];
  pending_merge?: {
    branch: string;
    operation_id?: string | null;
    generation?: number;
    actor?: string;
    source_branch?: string;
  } | null;
}

export const PullsPage: React.FC = () => {
  const { client, staticDemo } = useSession();
  const { repo, branches, defaultBranch, canWrite, version, refresh } = useRepo();
  const navigate = useNavigate();
  const [searchParams, setSearchParams] = useSearchParams();

  const stateFilter = searchParams.get("state") || "open";
  const initialSource = searchParams.get("source") || "";
  const initialTarget = searchParams.get("target") || defaultBranch || "main";

  const [newOpen, setNewOpen] = useState(Boolean(searchParams.get("new")));
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [sourceBranch, setSourceBranch] = useState(
    initialSource || branches.find((b) => b.name !== initialTarget)?.name || "",
  );
  const [targetBranch, setTargetBranch] = useState(initialTarget);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const loadPulls = useCallback(async () => {
    if (!client.repoData) throw new Error("Pull requests are unavailable in static demo mode.");
    return client.repoData<{ pulls: PullSummary[]; open_count: number }>(repo, "pulls", {
      state: stateFilter,
    });
  }, [client, repo, stateFilter, version]);

  const res = useResource(loadPulls, `pulls:${repo}:${stateFilter}`);
  const pulls = res.data?.pulls ?? [];

  async function handleCreate(event: FormEvent) {
    event.preventDefault();
    if (!client.mutate || busy) return;
    setBusy(true);
    setError("");
    try {
      const created = await client.mutate<PullSummary>(repo, "pulls", {
        title: title.trim(),
        description: description.trim(),
        source_branch: sourceBranch,
        target_branch: targetBranch,
      });
      setNewOpen(false);
      setTitle("");
      setDescription("");
      refresh();
      void navigate(pullDetailPath(repo, created.number));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="page-container gh-page">
      <div className="gh-page-head">
        <div>
          <h1 className="gh-page-title">Pull requests</h1>
          <p className="gh-page-subtitle">
            Review 3D CAD diffs, parameter changes, CI gates, and sign-offs before merging.
          </p>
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
          {canWrite && !staticDemo && client.mutate && (
            <button
              type="button"
              className="btn btn-primary"
              onClick={() => {
                setError("");
                if (!sourceBranch) {
                  setSourceBranch(branches.find((b) => b.name !== targetBranch)?.name ?? "");
                }
                setNewOpen(true);
              }}
            >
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
        <section className="section-panel">
          <div className="pr-list">
            {pulls.map((pr) => (
              <div key={pr.number} className="pr-row">
                <div className="pr-row-main">
                  <div className="pr-row-title-line">
                    <span className={`pill run-state-pill state-${pr.state}`}>{pr.state}</span>
                    <Link to={pullDetailPath(repo, pr.number)} className="pr-title-link">
                      #{pr.number} · {pr.title}
                    </Link>
                  </div>
                  <div className="pr-row-meta mono">
                    <span>{pr.source_branch} → {pr.target_branch}</span>
                    <span>by {pr.author}</span>
                    <span>updated <Timestamp value={pr.updated_at} /></span>
                  </div>
                </div>
                <div className="pr-row-badges">
                  {pr.latest_run && (
                    <Link
                      to={runPath(repo, pr.latest_run.id)}
                      className={`pill run-state-pill state-${pr.latest_run.state}`}
                    >
                      CI: {pr.latest_run.state}
                    </Link>
                  )}
                  <span className="pill">
                    {pr.review_summary.approval_count} approval{pr.review_summary.approval_count === 1 ? "" : "s"}
                  </span>
                  {pr.review_summary.changes_requested.length > 0 && (
                    <span className="pill run-state-pill state-failed">changes requested</span>
                  )}
                </div>
              </div>
            ))}
          </div>
        </section>
      )}

      <Dialog
        open={newOpen}
        title="New pull request"
        description="Compare a design or study branch against a target branch and trigger engineering checks."
        onClose={() => setNewOpen(false)}
      >
        <form className="account-form" onSubmit={(e) => void handleCreate(e)}>
          <div className="upload-stl-options">
            <label className="form-field">
              <span>Source branch (head)</span>
              <select
                className="ref-select form-select"
                value={sourceBranch}
                disabled={busy}
                onChange={(e) => setSourceBranch(e.target.value)}
                required
              >
                <option value="">Select branch…</option>
                {branches.map((b) => (
                  <option key={b.name} value={b.name}>{b.name}</option>
                ))}
              </select>
            </label>
            <label className="form-field">
              <span>Target branch (base)</span>
              <select
                className="ref-select form-select"
                value={targetBranch}
                disabled={busy}
                onChange={(e) => setTargetBranch(e.target.value)}
                required
              >
                {branches.map((b) => (
                  <option key={b.name} value={b.name}>{b.name}</option>
                ))}
              </select>
            </label>
          </div>
          <label className="form-field">
            <span>Title</span>
            <input
              type="text"
              value={title}
              placeholder="Increase bracket thickness to 4 mm"
              disabled={busy}
              onChange={(e) => setTitle(e.target.value)}
              required
            />
          </label>
          <label className="form-field">
            <span>Engineering notes (optional)</span>
            <textarea
              rows={4}
              value={description}
              placeholder="Summarize geometry changes, simulation results, and open questions…"
              disabled={busy}
              onChange={(e) => setDescription(e.target.value)}
            />
          </label>
          {error && <p className="form-error" role="alert">{error}</p>}
          <div className="modal-actions">
            <button type="button" className="btn" disabled={busy} onClick={() => setNewOpen(false)}>
              Cancel
            </button>
            <button type="submit" className="btn btn-primary" disabled={busy || !sourceBranch || !title.trim()}>
              {busy ? "Opening…" : "Open pull request"}
            </button>
          </div>
        </form>
      </Dialog>
    </div>
  );
};
