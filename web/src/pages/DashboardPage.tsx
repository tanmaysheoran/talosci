import React, { useRef, useState } from "react";
import { Link, Navigate } from "react-router";
import { comparePath, newProjectPath } from "../app/paths";
import { usePlugin, usePlugins } from "../app/PluginsContext";
import { useSession } from "../app/SessionContext";
import { Icon } from "../components/ui/Icon";
import { EmptyState, ErrorState, LoadingState } from "../components/ui/StatusMessage";
import type { Project, ProjectAction } from "../core/api";
import { useShortcut } from "../core/shortcuts";
import { filterProjects } from "./lists/columns";
import { ProjectActionDialog } from "./lists/ProjectActionDialog";
import { ProjectTable } from "./lists/ProjectTable";

export const DashboardPage: React.FC = () => {
  const { client, mode, staticDemo, projects, projectsLoading, projectsError, refreshProjects } = useSession();
  const { loading: pluginsLoading, templates } = usePlugins();
  const { ReplayViewer } = usePlugin("lapsim");
  const [filter, setFilter] = useState("");
  const [pendingAction, setPendingAction] = useState<{ project: Project; kind: ProjectAction["action"] } | null>(null);
  const filterInput = useRef<HTMLInputElement>(null);
  const filtered = filterProjects(projects, filter);
  useShortcut("/", "Filter projects", () => filterInput.current?.focus(), !staticDemo);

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
        </div>
        <div className="gh-page-actions">
          <input
            ref={filterInput}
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

      {projects.length > 0 && filtered.length === 0 && <p className="muted">No matching projects.</p>}

      {filtered.length > 0 && (
        <ProjectTable
          projects={filtered}
          all={projects}
          onAction={(project, kind) => setPendingAction({ project, kind })}
        />
      )}

      {pendingAction && <ProjectActionDialog {...pendingAction} onClose={() => setPendingAction(null)} />}
    </div>
  );
};
