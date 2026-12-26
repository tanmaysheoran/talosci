import { actionsPath, branchesPath, repoPath, repoSettingsPath } from "../../app/paths";
import type { Project } from "../api";
import { menuGroups, type MenuItem } from "../menuModel";

export const DELETE_UNAVAILABLE = "Only available for accessible local folders on supported systems.";

export interface ProjectActionContext {
  mode: "local" | "server" | "standalone" | "demo";
  staticDemo: boolean;
  userIsAdmin: boolean;
  origin: string;
  go: (path: string) => void;
  newTab: (path: string) => void;
  copy: (text: string, what: string) => Promise<void>;
  copyTable: (projects: Project[]) => Promise<void>;
  remove: (project: Project) => void;
  destroy: (project: Project) => void;
}

export function cloneCommand(origin: string, repo: string): string {
  return `talos login ${origin}\ntalos clone ${origin}/${encodeURIComponent(repo)}`;
}

export function canAdministerProject(
  project: Project,
  context: Pick<ProjectActionContext, "mode" | "staticDemo" | "userIsAdmin">,
): boolean {
  if (context.staticDemo) return false;
  return context.mode === "local" || context.mode === "standalone" || project.role === "admin" || context.userIsAdmin;
}

export function projectActions(projects: Project[], context: ProjectActionContext): MenuItem[] {
  if (projects.length === 0) return [];
  if (projects.length > 1) {
    const count = projects.length;
    return menuGroups([
      {
        id: "copy-names",
        label: `Copy ${count} names`,
        onSelect: () => context.copy(projects.map((project) => project.name).join("\n"), `${count} names`),
      },
      { id: "copy-table", label: "Copy as table", onSelect: () => context.copyTable(projects) },
    ]);
  }

  const [project] = projects;
  const { id, path, error } = project;
  const local = context.mode === "local" && !context.staticDemo;
  const unavailable = error || false;
  const comparable = Boolean(project.latest_snapshot) && (project.branch_count ?? 0) > 1;
  return menuGroups(
    [
      { id: "open", label: "Open", hint: "Enter", onSelect: () => context.go(repoPath(id)) },
      { id: "open-tab", label: "Open in new tab", onSelect: () => context.newTab(repoPath(id)) },
    ],
    [
      { id: "copy-name", label: "Copy name", onSelect: () => context.copy(project.name, "name") },
      local && path
        ? { id: "copy-path", label: "Copy folder path", onSelect: () => context.copy(path, "folder path") }
        : false,
      context.mode === "server" && {
        id: "copy-clone",
        label: "Copy clone command",
        onSelect: () => context.copy(cloneCommand(context.origin, id), "clone command"),
      },
    ],
    [
      { id: "branches", label: "Branches", disabled: unavailable, onSelect: () => context.go(branchesPath(id)) },
      { id: "actions", label: "Actions", disabled: unavailable, onSelect: () => context.go(actionsPath(id)) },
      comparable && {
        id: "compare",
        label: "Compare latest changes",
        disabled: unavailable,
        onSelect: () => context.go(`${repoPath(id)}/compare`),
      },
    ],
    [
      canAdministerProject(project, context) && {
        id: "settings",
        label: "Settings",
        disabled: unavailable,
        onSelect: () => context.go(repoSettingsPath(id)),
      },
    ],
    [
      local && { id: "remove", label: "Remove from Workbench…", danger: true, onSelect: () => context.remove(project) },
      local && {
        id: "delete",
        label: "Delete project and files…",
        danger: true,
        disabled: !project.delete_token && DELETE_UNAVAILABLE,
        onSelect: () => context.destroy(project),
      },
    ],
  );
}
