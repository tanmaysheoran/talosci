import React, { useMemo, useState } from "react";
import { Link, Navigate } from "react-router";
import { comparePath, newProjectPath, repoPath } from "../app/paths";
import { usePlugin, usePlugins } from "../app/PluginsContext";
import { useSession } from "../app/SessionContext";
import { Dialog } from "../components/ui/Dialog";
import { GateSummaryStatus } from "../components/diff/GateStatus";
import { Icon } from "../components/ui/Icon";
import { EmptyState, ErrorState, LoadingState } from "../components/ui/StatusMessage";
import type { Project, ProjectAction } from "../core/api";

type ProjectActionKind = ProjectAction["action"];

function formatRelativeTime(iso?: string | null): string {
  if (!iso) return "—";
  const time = Date.parse(iso);
  if (Number.isNaN(time)) return iso.slice(0, 16).replace("T", " ");
  const deltaSec = Math.max(0, Math.floor((Date.now() - time) / 1000));
  if (deltaSec < 60) return "just now";
  const mins = Math.floor(deltaSec / 60);
  if (mins < 60) return `${mins}m ago`;
  const hrs = Math.floor(mins / 60);
  if (hrs < 24) return `${hrs}h ago`;
  const days = Math.floor(hrs / 24);
  if (days < 30) return `${days}d ago`;
  return iso.slice(0, 10);
}

export const DashboardPage: React.FC = () => {
  const { client, mode, staticDemo, projects, projectsLoading, projectsError, refreshProjects } = useSession();
  const { loading: pluginsLoading, templates } = usePlugins();
  const { ReplayViewer } = usePlugin("lapsim");
  const [filter, setFilter] = useState("");
  const [pendingAction, setPendingAction] = useState<{ project: Project; kind: ProjectActionKind } | null>(null);
  const [typedName, setTypedName] = useState("");
  const [actionBusy, setActionBusy] = useState(false);
  const [actionError, setActionError] = useState("");

  const filtered = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return projects;
    return projects.filter(
      (p) =>
        p.name.toLowerCase().includes(q)
        || (p.description ?? "").toLowerCase().includes(q)
        || (p.regulation_profile ?? "").toLowerCase().includes(q),
    );
  }, [projects, filter]);

  const beginAction = (project: Project, kind: ProjectActionKind) => {
    setTypedName("");
    setActionError("");
    setPendingAction({ project, kind });
  };

  const closeAction = () => {
    if (!actionBusy) setPendingAction(null);
  };

  const confirmAction = async () => {
    if (!pendingAction || actionBusy || !client.projectAction) return;
    const { project, kind } = pendingAction;
    if (kind === "delete" && (!project.delete_token || typedName !== project.name)) return;

    const action: ProjectAction = kind === "remove"
      ? { action: "remove" }
      : { action: "delete", confirm_name: typedName, delete_token: project.delete_token! };
    setActionBusy(true);
    setActionError("");
    try {
      const result = await client.projectAction(project.id, action);
      if (result.id !== project.id || result.action !== kind) {
        throw new Error("The server did not confirm this project action.");
      }
      setPendingAction(null);
      refreshProjects();
    } catch (error) {
      setActionError(error instanceof Error ? error.message : String(error));
    } finally {
      setActionBusy(false);
    }
  };

  if (staticDemo && client.demoRefs) {
    if (pluginsLoading) return <LoadingState message="Loading demo…" />;
    return (
      <Navigate
        to={comparePath("demo", client.demoRefs.base, client.demoRefs.head, ReplayViewer && "replay")}
        replace
      />
    );
  }

  return (
    <div className="page-container gh-page">
      <div className="gh-page-head">
        <div>
          <h1 className="gh-page-title">Projects</h1>
          <p className="gh-page-subtitle">
            Engineering repositories with versioned geometry, simulation DAGs, and regression gates.
          </p>
        </div>
        <div className="gh-page-actions">
          <input
            type="search"
            className="gh-filter-input"
            placeholder="Filter projects…"
            aria-label="Filter projects"
            value={filter}
            onChange={(event) => setFilter(event.target.value)}
          />
          <Link to={newProjectPath()} className="btn btn-primary">
            <Icon name="plus" size={15} />
            <span>{mode === "local" ? "Open repository" : "New project"}</span>
          </Link>
        </div>
      </div>

      {projectsError && (
        <ErrorState
          title="Could not load projects"
          message={projectsError}
          onRetry={refreshProjects}
        />
      )}

      {projectsLoading && projects.length === 0 && <LoadingState message="Loading projects…" />}

      {!projectsLoading && !projectsError && projects.length === 0 && (
        <EmptyState
          title="No projects yet"
          description={
            mode === "local"
              ? "Open an existing local TalosCI repository to inspect files, models, and simulation diffs."
              : templates.length > 0
                ? "Create your first project from a template or start empty and upload your own files."
                : "Create your first project and upload your own files."
          }
          action={
            <Link to={newProjectPath()} className="btn btn-primary">
              <Icon name="plus" size={15} />
              <span>{mode === "local" ? "Open repository" : "Create a project"}</span>
            </Link>
          }
        />
      )}

      {filtered.length > 0 && (
        <div className="project-grid">
          {filtered.map((project) => (
            <article key={project.id} className="project-card">
              <div className="project-card-head">
                <Link to={repoPath(project.id)} className="project-card-title">
                  <Icon name="book" size={16} />
                  <span>{project.name}</span>
                </Link>
                <div className="project-card-badges">
                  {project.role && mode === "server" && <span className="pill">{project.role}</span>}
                  {project.regulation_profile && (
                    <span className="reg-tag">{project.regulation_profile}</span>
                  )}
                </div>
              </div>

              {project.description && (
                <p className="project-card-desc">{project.description}</p>
              )}

              {project.error ? (
                <p className="form-error">{project.error}</p>
              ) : project.latest_snapshot ? (
                <div className="project-card-snapshot">
                  <div className="project-snapshot-msg" title={project.latest_snapshot.message}>
                    {project.latest_snapshot.message}
                  </div>
                  <div className="project-snapshot-meta">
                    <span className="mono">{project.latest_snapshot.id.slice(0, 8)}</span>
                    <span>· {project.latest_snapshot.author}</span>
                    <GateSummaryStatus summary={project.latest_snapshot.gate_summary} />
                  </div>
                </div>
              ) : (
                <div className="project-card-snapshot project-card-empty">
                  Empty repository — upload files to create the first snapshot.
                </div>
              )}

              <footer className="project-card-foot">
                <span className="project-card-stat">
                  <Icon name="branch" size={13} />
                  <span>{project.branch_count ?? 0} branches</span>
                </span>
                {project.last_run && (
                  <span className={`pill run-state-pill state-${project.last_run.state}`}>
                    {project.last_run.profile}: {project.last_run.state}
                  </span>
                )}
                <span className="project-card-time" title={project.updated_at ?? undefined}>
                  {formatRelativeTime(project.updated_at)}
                </span>
              </footer>

              {mode === "local" && !staticDemo && (
                <div className="project-card-actions" aria-label={`Actions for ${project.name}`}>
                  <button type="button" className="btn btn-sm" disabled={actionBusy} onClick={() => beginAction(project, "remove")}>
                    Remove from Workbench
                  </button>
                  <button
                    type="button"
                    className="btn btn-sm btn-danger"
                    disabled={actionBusy || !project.delete_token}
                    title={!project.delete_token ? "Only available for accessible local folders on supported systems." : undefined}
                    onClick={() => beginAction(project, "delete")}
                  >
                    Delete project and files
                  </button>
                  {!project.delete_token && <span className="project-action-note">Only available for accessible local folders on supported systems.</span>}
                </div>
              )}
            </article>
          ))}
        </div>
      )}

      {pendingAction && (
        <Dialog
          open
          title={pendingAction.kind === "remove" ? "Remove project from Workbench" : "Delete project and files"}
          onClose={closeAction}
          footer={(
            <>
              <button type="button" className="btn" disabled={actionBusy} onClick={closeAction}>Cancel</button>
              <button
                type="button"
                className={`btn ${pendingAction.kind === "delete" ? "btn-danger" : "btn-primary"}`}
                disabled={actionBusy || (pendingAction.kind === "delete" && (!pendingAction.project.delete_token || typedName !== pendingAction.project.name))}
                onClick={() => void confirmAction()}
              >
                {actionBusy ? "Working…" : pendingAction.kind === "remove" ? "Remove from Workbench" : "Delete project and files"}
              </button>
            </>
          )}
        >
          {pendingAction.kind === "remove" ? (
            <p>
              Remove {pendingAction.project.name} from this Workbench? Your files and Talos history stay on disk. You can also remove an entry if the folder no longer exists.
            </p>
          ) : (
            <div className="project-delete-warning">
              <p><strong>This permanently deletes the local folder, including untracked files, and all Talos history. This cannot be undone.</strong></p>
              <label className="form-field">
                Local folder
                <code className="project-action-path">{pendingAction.project.path ?? "Folder path unavailable"}</code>
              </label>
              <label className="form-field">
                <span className="project-delete-prompt">Type <strong>{pendingAction.project.name}</strong> to confirm</span>
                <input
                  autoFocus
                  aria-label="Type project name to confirm"
                  value={typedName}
                  onChange={(event) => setTypedName(event.target.value)}
                  disabled={actionBusy}
                />
              </label>
            </div>
          )}
          {pendingAction.project.path && pendingAction.kind === "remove" && (
            <p className="project-action-path-label">Local folder: <code className="project-action-path">{pendingAction.project.path}</code></p>
          )}
          {actionError && <p className="form-error" role="alert">{actionError}</p>}
        </Dialog>
      )}
    </div>
  );
};
