import React, { useCallback, useMemo, useState } from "react";
import { Link, Navigate, useNavigate, useParams, useSearchParams } from "react-router";
import { comparePath, parseRange, pullsPath, treePath, type CompareView } from "../app/paths";
import { usePlugin, usePlugins } from "../app/PluginsContext";
import { useRepo } from "../app/RepoContext";
import { useSession } from "../app/SessionContext";
import { useTheme } from "../app/ThemeContext";
import { Icon } from "../components/ui/Icon";
import { RefPicker } from "../components/ui/RefPicker";
import { ReportViewer } from "../components/diff/ReportModal";
import { PluginBoundary } from "../components/ui/PluginBoundary";
import { EmptyState, ErrorState, LoadingState } from "../components/ui/StatusMessage";
import { useResource } from "../core/useResource";
import { BranchActions } from "../viewers/review/BranchActions";
import { DiffReviewPage } from "./DiffReviewPage";
import { ModelComparePage } from "./ModelComparePage";

export const ComparePage: React.FC = () => {
  const { client, mode, staticDemo } = useSession();
  const { theme } = useTheme();
  const { loading: pluginsLoading } = usePlugins();
  const { ReplayViewer } = usePlugin("lapsim");
  const {
    repo,
    status,
    snapshots,
    branches,
    branchNames,
    defaultBase,
    defaultHead,
    role,
    canWrite,
    version,
    refresh,
  } = useRepo();
  const params = useParams();
  const [searchParams, setSearchParams] = useSearchParams();
  const navigate = useNavigate();
  const [mergeOpen, setMergeOpen] = useState(false);

  const rawRange = params["*"] ?? "";
  const parsed = useMemo(() => parseRange(rawRange, branchNames), [rawRange, branchNames]);

  const rawView = searchParams.get("view");
  const view: CompareView =
    rawView === "models" || rawView === "replay" || rawView === "report" ? rawView : "review";

  const baseRef = client.demoRefs?.base ?? (parsed?.base || defaultBase || "");
  const headRef = client.demoRefs?.head ?? (parsed?.head || defaultHead || "");

  const loadDiff = useCallback(
    () => client.diff(repo, baseRef, headRef),
    [client, repo, baseRef, headRef, version],
  );
  const diffRes = useResource(
    (view === "review" || view === "models") && baseRef && headRef ? loadDiff : null,
  );

  if (staticDemo && client.demoRefs) {
    const expectedBase = client.demoRefs.base;
    const expectedHead = client.demoRefs.head;
    if (!parsed || parsed.base !== expectedBase || parsed.head !== expectedHead) {
      return <Navigate to={comparePath(repo, expectedBase, expectedHead, view)} replace />;
    }
  } else if (!parsed && baseRef && headRef && status?.status.head_snapshot !== null) {
    return <Navigate to={comparePath(repo, baseRef, headRef, view)} replace />;
  }

  const setRefs = (nextBase: string, nextHead: string) => {
    void navigate(comparePath(repo, nextBase, nextHead, view));
  };

  const setView = (nextView: CompareView) => {
    if (nextView === "review") {
      setSearchParams({});
    } else {
      setSearchParams({ view: nextView });
    }
  };

  return (
    <div className="compare-page">
      <div className="compare-bar">
        <div className="compare-bar-inner">
          <div className="revision-toolbar" role="group" aria-label="Comparison revisions">
            <RefPicker
              label="Base"
              value={baseRef}
              branches={branches}
              snapshots={snapshots?.snapshots ?? []}
              disabled={staticDemo}
              onChange={(base) => setRefs(base, headRef)}
            />
            <button
              type="button"
              className="btn btn-icon swap-refs"
              onClick={() => setRefs(headRef, baseRef)}
              disabled={staticDemo || !baseRef || !headRef || baseRef === headRef}
              title="Swap base and head"
              aria-label="Swap base and head"
            >
              <Icon name="swap" size={16} />
            </button>
            <RefPicker
              label="Head"
              value={headRef}
              branches={branches}
              snapshots={snapshots?.snapshots ?? []}
              disabled={staticDemo}
              onChange={(head) => setRefs(baseRef, head)}
            />
          </div>

          <div className="compare-bar-right">
            <div className="cad-seg-bar" role="tablist" aria-label="Compare mode">
              {(
                [
                  ["review", "Review"],
                  ["models", "Models"],
                  ["replay", "Replay"],
                  ["report", "Report"],
                ] as const
              ).filter(([id]) => id !== "replay" || ReplayViewer).map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  role="tab"
                  aria-selected={view === id}
                  className={`cad-seg-btn ${view === id ? "is-active" : ""}`}
                  onClick={() => setView(id)}
                >
                  {label}
                </button>
              ))}
            </div>
            {canWrite && !staticDemo && baseRef && headRef && baseRef !== headRef && branchNames.includes(headRef) && branchNames.includes(baseRef) && (
              <Link
                to={`${pullsPath(repo)}?new=1&source=${encodeURIComponent(headRef)}&target=${encodeURIComponent(baseRef)}`}
                className="btn btn-sm btn-primary"
              >
                <Icon name="plus" size={14} />
                <span>Open PR</span>
              </Link>
            )}
            {canWrite && !staticDemo && client.mutate && (
              <button
                type="button"
                className="btn btn-sm"
                aria-expanded={mergeOpen}
                onClick={() => setMergeOpen((v) => !v)}
              >
                <Icon name="branch" size={14} />
                <span>{mergeOpen ? "Hide merge" : "Merge"}</span>
              </button>
            )}
          </div>
        </div>
      </div>

      {mergeOpen && canWrite && !staticDemo && client.mutate && (
        <div className="page-container">
          <BranchActions
            client={client}
            repo={repo}
            theme={theme}
            branches={branches}
            comparison={{ base: baseRef, head: headRef }}
            version={version}
            role={role}
            mode={mode}
            refreshMetadata={refresh}
            selectHead={(head) => void navigate(comparePath(repo, baseRef, head, view))}
            replaceRef={(_ref, replacement) => void navigate(treePath(repo, replacement))}
          />
        </div>
      )}

      {status?.status.head_snapshot === null && !headRef ? (
        <div className="page-container">
          <EmptyState
            title="No snapshots yet"
            description="Create or upload a file in the Code tab before comparing revisions."
          />
        </div>
      ) : view === "replay" && ReplayViewer ? (
        <PluginBoundary name="lap replay">
          <ReplayViewer
            client={client}
            repo={repo}
            comparison={{ base: baseRef, head: headRef }}
            version={version}
          />
        </PluginBoundary>
      ) : view === "replay" ? (
        <div className="page-container">
          {pluginsLoading ? <LoadingState message="Loading lap replay…" /> : (
            <EmptyState
              title="Lap replay is not installed"
              description="Add the lapsim component to this server to replay stored laps."
              action={
                <button type="button" className="btn btn-primary" onClick={() => setView("review")}>
                  Open review
                </button>
              }
            />
          )}
        </div>
      ) : view === "report" ? (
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
      ) : diffRes.error ? (
        <div className="page-container">
          <ErrorState
            title="Failed to compute diff"
            message={diffRes.error}
            onRetry={diffRes.reload}
          />
        </div>
      ) : view === "models" ? (
        <ModelComparePage
          client={client}
          repo={repo}
          diff={diffRes.data}
          loading={diffRes.loading}
          baseRef={baseRef}
          headRef={headRef}
          theme={theme}
        />
      ) : (
        <DiffReviewPage
          client={client}
          repo={repo}
          diff={diffRes.data}
          loading={diffRes.loading}
          baseRef={baseRef}
          headRef={headRef}
          theme={theme}
          onOpenModels={(meshPath) =>
            void navigate(
              `${comparePath(repo, baseRef, headRef, "models")}&mesh=${encodeURIComponent(meshPath)}`,
            )
          }
        />
      )}
    </div>
  );
};
