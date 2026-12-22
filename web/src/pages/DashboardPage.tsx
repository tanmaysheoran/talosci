import React, { useMemo, useState } from "react";
import { Link, Navigate } from "react-router";
import { comparePath, newProjectPath, repoPath } from "../app/paths";
import { usePlugin, usePlugins } from "../app/PluginsContext";
import { useSession } from "../app/SessionContext";
import { GateSummaryStatus } from "../components/diff/GateStatus";
import { Icon } from "../components/ui/Icon";
import { EmptyState, ErrorState, LoadingState } from "../components/ui/StatusMessage";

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
            </article>
          ))}
        </div>
      )}
    </div>
  );
};
