import { Link } from "react-router";
import { repoPath, runPath } from "../../app/paths";
import { useSession } from "../../app/SessionContext";
import { GateSummaryStatus } from "../../components/diff/GateStatus";
import { MenuButton, useMenu, type OpenMenu } from "../../components/ui/Menu";
import { SortHeader } from "../../components/ui/SortHeader";
import { projectActions } from "../../core/actions/projectActions";
import type { Project } from "../../core/api";
import { toTsv, useCopy } from "../../core/copy";
import { sortRows, useSort } from "../../core/sorting";
import { useListSelection } from "../../core/useListSelection";
import { PROJECT_SORT, projectColumns } from "./columns";
import { formatRelativeTime } from "./format";
import { useLinks } from "./useLinks";

export function projectTable(projects: Project[]): string {
  return toTsv(
    ["Name", "Description", "Regulation profile", "Last commit", "Commit ID", "Author", "Branches", "Updated"],
    projects.map((project) => [
      project.name,
      project.description ?? "",
      project.regulation_profile ?? "",
      project.error ?? project.latest_snapshot?.message ?? "",
      project.latest_snapshot?.id.slice(0, 8) ?? "",
      project.latest_snapshot?.author ?? "",
      String(project.branch_count ?? ""),
      project.updated_at ?? "",
    ]),
  );
}

export function ProjectTable({ projects, all, onAction }: {
  projects: Project[];
  all: Project[];
  onAction: (project: Project, kind: "remove" | "delete") => void;
}) {
  const { mode, staticDemo, session } = useSession();
  const { sort, toggle } = useSort("projects", PROJECT_SORT);
  const rows = sortRows(projects, sort, projectColumns);
  const menu = useMenu();
  const copy = useCopy();
  const links = useLinks();
  const selection = useListSelection(rows.map((project) => project.id), {
    onOpen: (id) => links.go(repoPath(id)),
    onMenu: (id, element) => menu.openFrom(element, rowMenu(id)),
  });

  function rowMenu(id: string): OpenMenu {
    const ids = selection.selectForMenu(id);
    const chosen = rows.filter((project) => ids.includes(project.id));
    return {
      label: chosen.length === 1 ? chosen[0].name : `${chosen.length} projects`,
      items: projectActions(chosen, {
        ...links,
        mode,
        staticDemo,
        userIsAdmin: Boolean(session?.user.admin),
        origin: window.location.origin,
        copy,
        copyTable: (list) => copy(projectTable(list), `${list.length} rows`),
        remove: (project) => onAction(project, "remove"),
        destroy: (project) => onAction(project, "delete"),
      }),
    };
  }

  const show = {
    regulation: all.some((project) => project.regulation_profile),
    role: mode === "server" && all.some((project) => project.role),
    commit: all.some((project) => project.latest_snapshot || project.error),
    gates: all.some((project) => {
      const summary = project.latest_snapshot?.gate_summary;
      return summary && summary.passed + summary.warned + summary.failed > 0;
    }),
    branches: all.some((project) => project.branch_count),
    run: all.some((project) => project.last_run),
    updated: all.some((project) => project.updated_at),
  };
  const header = (column: string, label: string, className: string) => (
    <SortHeader column={column} label={label} sort={sort} onToggle={toggle} className={className} />
  );

  return (
    <section className="section-panel">
      <div className="table-scroll">
        <table className="data-table list-table" role="grid" aria-multiselectable="true" aria-label="Projects">
          <thead>
            <tr>
              {header("name", "Name", "cell-fill")}
              {show.regulation && header("regulation", "Regulation profile", "col-fit col-wide")}
              {show.role && header("role", "Role", "col-fit col-wide")}
              {show.commit && header("commit", "Last commit", "cell-fill col-mid")}
              {show.gates && header("gates", "Gates", "col-fit col-mid")}
              {show.branches && header("branches", "Branches", "col-fit right col-wide")}
              {show.run && header("run", "Last run", "col-fit col-wide")}
              {show.updated && header("updated", "Updated", "col-fit")}
              <th className="col-menu" aria-label="Actions" />
            </tr>
          </thead>
          <tbody>
            {rows.map((project) => {
              const commit = project.latest_snapshot;
              return (
                <tr
                  key={project.id}
                  {...selection.rowProps(project.id)}
                  onContextMenu={menu.contextMenuHandler(() => rowMenu(project.id))}
                >
                  <td className="cell-fill">
                    <Link to={repoPath(project.id)} className="table-link">{project.name}</Link>
                    {project.description && (
                      <span className="muted cell-note" title={project.description}>{project.description}</span>
                    )}
                    {project.error && <span className="form-error cell-narrow">{project.error}</span>}
                  </td>
                  {show.regulation && <td className="col-fit col-wide">{project.regulation_profile}</td>}
                  {show.role && <td className="col-fit col-wide">{project.role}</td>}
                  {show.commit && (
                    <td
                      className="cell-fill col-mid"
                      title={project.error || (commit ? `${commit.message}\n${commit.id.slice(0, 8)} · ${commit.author}` : undefined)}
                    >
                      {project.error ? (
                        <span className="form-error">{project.error}</span>
                      ) : commit ? (
                        <div className="cell-split">
                          <span>{commit.message}</span>
                          <span className="muted cell-note">
                            <span className="mono">{commit.id.slice(0, 8)}</span> · {commit.author}
                          </span>
                        </div>
                      ) : (
                        <span className="muted">No commits</span>
                      )}
                    </td>
                  )}
                  {show.gates && (
                    <td className="col-fit col-mid">
                      {!project.error && commit && <GateSummaryStatus summary={commit.gate_summary} />}
                    </td>
                  )}
                  {show.branches && <td className="col-fit right col-wide">{project.branch_count}</td>}
                  {show.run && (
                    <td className="col-fit col-wide">
                      {project.last_run && (
                        <Link
                          to={runPath(project.id, project.last_run.id)}
                          className={`pill run-state-pill state-${project.last_run.state}`}
                        >
                          {project.last_run.profile}: {project.last_run.state}
                        </Link>
                      )}
                    </td>
                  )}
                  {show.updated && (
                    <td className="col-fit" title={project.updated_at ?? undefined}>
                      {formatRelativeTime(project.updated_at)}
                    </td>
                  )}
                  <td className="col-menu">
                    <MenuButton label={`Actions for ${project.name}`} build={() => rowMenu(project.id)} />
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}
