import React, { useCallback, useState, type FormEvent } from "react";
import { Link, useParams } from "react-router";
import { comparePath, pullsPath, runPath } from "../app/paths";
import { usePlugin } from "../app/PluginsContext";
import { useRepo } from "../app/RepoContext";
import { useSession } from "../app/SessionContext";
import { useTheme } from "../app/ThemeContext";
import { Icon } from "../components/ui/Icon";
import { ReportViewer } from "../components/diff/ReportModal";
import { PluginBoundary } from "../components/ui/PluginBoundary";
import { ErrorState, LoadingState } from "../components/ui/StatusMessage";
import { useAsyncAction } from "../core/useAsyncAction";
import { useResource } from "../core/useResource";
import { DiffReviewPage } from "./DiffReviewPage";
import { ModelComparePage } from "./ModelComparePage";
import type { PullSummary } from "./PullsPage";
import { Timestamp } from "../components/ui/Timestamp";
import { MeshMergeReview } from "../viewers/review/MeshMergeReview";
import type { PendingMergeState } from "../viewers/review/meshMergeTypes";

interface PrReview {
  id: number;
  reviewer: string;
  state: "approved" | "changes_requested" | "commented";
  body: string;
  snapshot_id: string | null;
  created_at: string;
}

interface PrComment {
  id: number;
  author: string;
  body: string;
  path: string | null;
  anchor: { kind?: "3d" | "line"; point_mm?: [number, number, number]; line?: number } | null;
  created_at: string;
}

interface PullRewrite {
  original: string;
  actor: string;
  operation: string;
  validation_required: boolean;
  created_at: string;
}

interface PullDetail extends PullSummary {
  reviews: PrReview[];
  comments: PrComment[];
  rewrites?: PullRewrite[];
  policy: {
    required_approvals: number;
    require_passing_gates: boolean;
  };
}

type PrTab = "conversation" | "diff" | "models" | "replay" | "report";

export const PullDetailPage: React.FC = () => {
  const { client, staticDemo } = useSession();
  const { repo, canWrite, isRepoAdmin, version, refresh } = useRepo();
  const { theme } = useTheme();
  const { ReplayViewer } = usePlugin("lapsim");
  const { prNumber = "" } = useParams();

  const [tab, setTab] = useState<PrTab>("conversation");
  const [reviewState, setReviewState] = useState<"approved" | "changes_requested" | "commented">("approved");
  const [reviewBody, setReviewBody] = useState("");
  const [commentBody, setCommentBody] = useState("");
  const [pinCoords, setPinCoords] = useState<[number, number, number] | null>(null);
  const [pinPath, setPinPath] = useState("");
  const { busy, error: actionError, notice: actionNotice, run } = useAsyncAction();

  const loadPr = useCallback(async () => {
    if (!client.repoData) throw new Error("Pull requests are unavailable.");
    return client.repoData<PullDetail>(repo, `pulls/${encodeURIComponent(prNumber)}`);
  }, [client, repo, prNumber, version]);

  const prRes = useResource(prNumber ? loadPr : null, `pr:${repo}:${prNumber}`);
  const pr = prRes.data;

  const baseRef = pr?.base_snapshot || pr?.target_branch || "";
  const headRef = pr?.head_snapshot || pr?.source_branch || "";

  const loadDiff = useCallback(
    () => client.diff(repo, baseRef, headRef),
    [client, repo, baseRef, headRef, version],
  );
  const diffRes = useResource(
    (tab === "diff" || tab === "models") && baseRef && headRef ? loadDiff : null,
  );

  async function submitReview(event: FormEvent) {
    event.preventDefault();
    if (!pr || !client.mutate || busy) return;
    await run(async () => {
      await client.mutate!(repo, `pulls/${pr.number}/reviews`, {
        state: reviewState,
        body: reviewBody.trim(),
      });
      setReviewBody("");
      prRes.reload();
    }, { notice: `Submitted review (${reviewState}).` });
  }

  async function submitComment(event: FormEvent) {
    event.preventDefault();
    if (!pr || !client.mutate || busy || !commentBody.trim()) return;
    await run(async () => {
      await client.mutate!(repo, `pulls/${pr.number}/comments`, {
        body: commentBody.trim(),
        path: pinPath.trim() || undefined,
        anchor: pinCoords ? { kind: "3d", point_mm: pinCoords } : undefined,
      });
      setCommentBody("");
      setPinCoords(null);
      setPinPath("");
      prRes.reload();
    });
  }

  const loadPendingMerge = useCallback(async () => {
    if (!client.repoData || !pr?.pending_merge) return null;
    const state = await client.repoData<PendingMergeState>(repo, `merge?branch=${encodeURIComponent(pr.target_branch)}`);
    if (state.pr_number !== pr.number || state.operation_id !== pr.pending_merge.operation_id) {
      throw new Error("The pending merge has changed. Reload the pull request.");
    }
    return state;
  }, [client, repo, pr?.number, pr?.target_branch, pr?.pending_merge?.operation_id, pr?.pending_merge?.generation, version]);
  const pendingMergeRes = useResource(
    pr?.pending_merge ? loadPendingMerge : null,
    `pr-merge:${repo}:${prNumber}:${pr?.pending_merge?.operation_id}:${pr?.pending_merge?.generation ?? 0}`,
  );

  async function handleMerge(adminOverride = false) {
    if (!pr || !client.mutate || busy) return;
    const mutate = client.mutate;
    await run(async () => {
      const res = await mutate<{ pending?: boolean; status?: string }>(
        repo,
        `pulls/${pr.number}/merge`,
        { admin_override: adminOverride },
      );
      refresh();
      prRes.reload();
      if (res?.pending) {
        pendingMergeRes.reload();
      }
    }, { notice: `Updated merge status for #${pr.number} targeting ${pr.target_branch}.` });
  }

  async function handleToggleClose() {
    if (!pr || !client.mutate || busy) return;
    await run(async () => {
      const nextState = pr.state === "open" ? "closed" : "open";
      await client.mutate!(repo, `pulls/${pr.number}`, { state: nextState }, "PATCH");
      prRes.reload();
    });
  }

  if (prRes.loading && !pr) {
    return (
      <div className="page-container gh-page">
        <LoadingState message="Loading pull request…" />
      </div>
    );
  }

  if (prRes.error || !pr) {
    return (
      <div className="page-container gh-page">
        <ErrorState
          title="Pull request not found"
          message={prRes.error ?? "This pull request does not exist."}
          onRetry={prRes.reload}
        />
      </div>
    );
  }

  return (
    <div className="gh-page">
      <div className="page-container">
        <div className="gh-page-head">
          <div>
            <div className="run-title-line">
              <Link to={pullsPath(repo)} className="crumb-link">Pulls</Link>
              <span className="crumb-sep">/</span>
              <h1 className="gh-page-title">
                #{pr.number} · {pr.title}
              </h1>
              <span className={`pill run-state-pill state-${pr.state}`}>{pr.state}</span>
            </div>
            <p className="gh-page-subtitle mono">
              {pr.source_branch} → {pr.target_branch} · opened by {pr.author} ·{" "}
              {pr.review_summary.approval_count} approval(s)
              {pr.latest_run ? (
                <>
                  {" · "}
                  <Link to={runPath(repo, pr.latest_run.id)} className="crumb-link">
                    CI: {pr.latest_run.state}
                  </Link>
                </>
              ) : null}
            </p>
          </div>
          <div className="gh-page-actions">
            <Link to={comparePath(repo, pr.target_branch, pr.source_branch)} className="btn btn-sm">
              <Icon name="diff" size={14} />
              <span>Full compare</span>
            </Link>
            {canWrite && pr.state !== "merged" && !staticDemo && (
              <button type="button" className="btn btn-sm" disabled={busy} onClick={() => void handleToggleClose()}>
                {pr.state === "open" ? "Close PR" : "Reopen PR"}
              </button>
            )}
          </div>
        </div>

        <div className="pr-tabs-bar">
          <div className="cad-seg-bar" role="tablist" aria-label="Pull request sections">
            {(
              [
                ["conversation", `Conversation (${pr.comments.length + pr.reviews.length})`],
                ["diff", "Engineering diff"],
                ["models", "3D Models"],
                ["replay", "Lap replay"],
                ["report", "Design report"],
              ] as const
            ).filter(([id]) => id !== "replay" || ReplayViewer).map(([id, label]) => (
              <button
                key={id}
                type="button"
                role="tab"
                aria-selected={tab === id}
                className={`cad-seg-btn ${tab === id ? "is-active" : ""}`}
                onClick={() => setTab(id)}
              >
                {label}
              </button>
            ))}
          </div>
        </div>

        {actionError && <p className="form-error" role="alert">{actionError}</p>}
        {actionNotice && <p className="form-notice" role="status">{actionNotice}</p>}
        {pr.rewrites && pr.rewrites.length > 0 && (
          <p className="form-error" role="status">
            History rewritten ({pr.rewrites.map((r) => `${r.operation} from ${r.original.slice(0, 10)}`).join(", ")})
            {pr.rewrites.some((r) => r.validation_required)
              ? " — fresh review and CI validation required."
              : "."}
          </p>
        )}
      </div>

      {tab === "conversation" && (
        <div className="page-container pr-conv-grid">
          <div className="pr-conv-main">
            {pr.description && (
              <section className="section-panel pr-card-pad">
                <h3>Description</h3>
                <p className="pr-body-text">{pr.description}</p>
              </section>
            )}

            <section className="section-panel pr-card-pad">
              <h3>Merge status</h3>
              {pr.state === "merged" ? (
                <p className="delta-good">
                  Merged into <code>{pr.target_branch}</code> by <strong>{pr.merged_by}</strong>.
                </p>
              ) : (
                <>
                  {pr.blockers.length > 0 ? (
                    <ul className="pr-blocker-list">
                      {pr.blockers.map((b) => (
                        <li key={b}>{b}</li>
                      ))}
                    </ul>
                  ) : (
                    <p className="delta-good">All required checks and approvals are satisfied.</p>
                  )}
                  {canWrite && pr.state === "open" && !staticDemo && !pr.pending_merge && (
                    <div className="inline-actions">
                      <button
                        type="button"
                        className="btn btn-primary"
                        disabled={busy || !pr.mergeable}
                        onClick={() => void handleMerge(false)}
                      >
                        {busy ? "Merging…" : `Merge into ${pr.target_branch}`}
                      </button>
                      {!pr.mergeable && isRepoAdmin && (
                        <button
                          type="button"
                          className="btn btn-danger"
                          disabled={busy}
                          onClick={() => void handleMerge(true)}
                        >
                          Admin override merge
                        </button>
                      )}
                    </div>
                  )}
                  {pr.pending_merge && pendingMergeRes.error && <p role="alert">{pendingMergeRes.error}</p>}
                  {pr.pending_merge && pendingMergeRes.data?.operation_id && (
                    <MeshMergeReview
                      client={client}
                      repo={repo}
                      branch={pr.target_branch}
                      theme={theme}
                      pending={pendingMergeRes.data}
                      ordinaryConflictCount={
                        (pendingMergeRes.data.conflicts ?? []).filter(
                          (c) => c.kind !== "binary:mesh.openfoam",
                        ).length
                      }
                      onUpdated={() => {
                        refresh();
                        prRes.reload();
                        pendingMergeRes.reload();
                      }}
                    />
                  )}
                </>
              )}
            </section>

            <section className="section-panel pr-card-pad">
              <h3>Reviews &amp; comments</h3>
              {pr.reviews.length === 0 && pr.comments.length === 0 && (
                <p className="muted">No reviews or comments yet.</p>
              )}
              <div className="pr-timeline">
                {pr.reviews.map((rev) => (
                  <div key={`rev-${rev.id}`} className="pr-timeline-item">
                    <div className="pr-timeline-head">
                      <strong>{rev.reviewer}</strong>
                      <span className={`pill run-state-pill state-${rev.state === "approved" ? "completed" : rev.state === "changes_requested" ? "failed" : "queued"}`}>
                        {rev.state.replace("_", " ")}
                      </span>
                      <span className="muted mono"><Timestamp value={rev.created_at} /></span>
                    </div>
                    {rev.body && <p className="pr-body-text">{rev.body}</p>}
                  </div>
                ))}
                {pr.comments.map((c) => (
                  <div key={`c-${c.id}`} className="pr-timeline-item">
                    <div className="pr-timeline-head">
                      <strong>{c.author}</strong>
                      {c.path && <span className="pill mono">{c.path}</span>}
                      {c.anchor?.point_mm && (
                        <span className="pill pill-accent mono">
                          3D pin ({c.anchor.point_mm.map((v) => v.toFixed(1)).join(", ")} mm)
                        </span>
                      )}
                      <span className="muted mono"><Timestamp value={c.created_at} /></span>
                    </div>
                    <p className="pr-body-text">{c.body}</p>
                  </div>
                ))}
              </div>

              {!staticDemo && client.mutate && (
                <form className="account-form pr-comment-form" onSubmit={(e) => void submitComment(e)}>
                  <label className="form-field">
                    <span>Add comment</span>
                    <textarea
                      rows={3}
                      value={commentBody}
                      placeholder="Leave design feedback or attach optional 3D coordinates (mm)…"
                      disabled={busy}
                      onChange={(e) => setCommentBody(e.target.value)}
                      required
                    />
                  </label>
                  <div className="upload-stl-options">
                    <label className="form-field">
                      <span>File path (optional)</span>
                      <input
                        type="text"
                        value={pinPath}
                        placeholder="cad/bracket.stl"
                        disabled={busy}
                        onChange={(e) => setPinPath(e.target.value)}
                      />
                    </label>
                    <label className="form-field">
                      <span>3D Pin X, Y, Z mm (optional)</span>
                      <input
                        type="text"
                        value={pinCoords ? pinCoords.join(", ") : ""}
                        placeholder="e.g. 240, 0, 620"
                        disabled={busy}
                        onChange={(e) => {
                          const parts = e.target.value.split(",").map((s) => Number(s.trim()));
                          if (parts.length === 3 && parts.every((n) => Number.isFinite(n))) {
                            setPinCoords([parts[0], parts[1], parts[2]]);
                          } else if (!e.target.value.trim()) {
                            setPinCoords(null);
                          }
                        }}
                      />
                    </label>
                  </div>
                  <div className="inline-actions">
                    <button type="submit" className="btn btn-primary" disabled={busy || !commentBody.trim()}>
                      Post comment
                    </button>
                  </div>
                </form>
              )}
            </section>
          </div>

          <aside className="pr-conv-side">
            {!staticDemo && client.mutate && (
              <section className="section-panel pr-card-pad">
                <h3>Submit review</h3>
                <form className="account-form" onSubmit={(e) => void submitReview(e)}>
                  <label className="form-field">
                    <span>Decision</span>
                    <select
                      className="ref-select form-select"
                      value={reviewState}
                      disabled={busy}
                      onChange={(e) =>
                        setReviewState(e.target.value as "approved" | "changes_requested" | "commented")
                      }
                    >
                      <option value="approved">Approve</option>
                      <option value="changes_requested">Request changes</option>
                      <option value="commented">Comment only</option>
                    </select>
                  </label>
                  <label className="form-field">
                    <span>Review summary</span>
                    <textarea
                      rows={3}
                      value={reviewBody}
                      placeholder="LGTM — geometry checked and all gates pass."
                      disabled={busy}
                      onChange={(e) => setReviewBody(e.target.value)}
                    />
                  </label>
                  <button type="submit" className="btn btn-primary" disabled={busy}>
                    Submit review
                  </button>
                </form>
              </section>
            )}
          </aside>
        </div>
      )}

      {tab === "diff" && (
        <DiffReviewPage
          client={client}
          repo={repo}
          diff={diffRes.data}
          loading={diffRes.loading}
          baseRef={baseRef}
          headRef={headRef}
          theme={theme}
        />
      )}

      {tab === "models" && (
        <ModelComparePage
          client={client}
          repo={repo}
          diff={diffRes.data}
          loading={diffRes.loading}
          baseRef={baseRef}
          headRef={headRef}
          theme={theme}
        />
      )}

      {tab === "replay" && ReplayViewer && (
        <PluginBoundary name="lap replay">
          <ReplayViewer
            client={client}
            repo={repo}
            comparison={{ base: baseRef, head: headRef }}
            version={version}
          />
        </PluginBoundary>
      )}

      {tab === "report" && (
        <div className="page-container">
          <section className="section-panel compare-report-section">
            <ReportViewer
              client={client}
              repo={repo}
              baseRef={baseRef}
              headRef={headRef}
              initialFormat="markdown"
            />
          </section>
        </div>
      )}
    </div>
  );
};
