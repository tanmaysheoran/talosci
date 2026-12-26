import { blobPath, repoPath, treePath } from "../../app/paths";
import type { Project } from "../../core/api";
import type { BranchInfo, SnapshotLogEntry } from "../../types";
import { prepare, rankItems, type Prepared } from "./rank";

export interface JumpItem {
  id: string;
  label: string;
  detail?: string;
  pill?: string;
  mono?: boolean;
  to?: string;
  run?: () => void;
}

export interface JumpGroup {
  id: string;
  label: string;
  items: JumpItem[];
}

export interface JumpRepo {
  repo: string;
  ref: string;
  snapshot: string | null;
  ready: boolean;
  version: number;
  branches: readonly BranchInfo[];
  commits: readonly SnapshotLogEntry[];
  pages: readonly { label: string; to: string }[];
}

export interface JumpInput {
  query: string;
  filesOnly: boolean;
  repo: JumpRepo | null;
  files: readonly Prepared<string>[] | null;
  recentFiles: readonly string[];
  recentProjects: readonly string[];
  projects: readonly Project[];
  actions: readonly JumpItem[];
}

export const CAPS = { files: 8, branches: 5, tags: 4, commits: 5, projects: 8, filesOnly: 30 };

export function prepareFiles(paths: readonly string[]): Prepared<string>[] {
  return prepare(paths, (path) => ({ name: path.slice(path.lastIndexOf("/") + 1), full: path }));
}

function fileItems(repo: JumpRepo, paths: readonly string[]): JumpItem[] {
  return paths.map((path) => ({
    id: `file:${path}`, label: path, mono: true, to: blobPath(repo.repo, repo.ref, path),
  }));
}

function files(input: JumpInput, repo: JumpRepo, query: string): JumpItem[] {
  const cap = input.filesOnly ? CAPS.filesOnly : CAPS.files;
  if (query) return fileItems(repo, rankItems(input.files ?? [], query, cap));
  const present = input.files && new Set(input.files.map(({ item }) => item));
  const recent = input.recentFiles.filter((path) => !present || present.has(path)).slice(0, cap);
  if (!input.filesOnly) return fileItems(repo, recent);
  const rest = (input.files ?? [])
    .slice(0, cap + recent.length)
    .map(({ item }) => item)
    .filter((path) => !recent.includes(path));
  return fileItems(repo, [...recent, ...rest].slice(0, cap));
}

function branches(repo: JumpRepo, query: string): JumpItem[] {
  const prepared = prepare(repo.branches, ({ name }) => ({ name }));
  return rankItems(prepared, query, CAPS.branches).map(({ name }) => ({
    id: `branch:${name}`, label: name, mono: true, to: treePath(repo.repo, name),
  }));
}

function tags(repo: JumpRepo, query: string): JumpItem[] {
  const all = repo.commits.flatMap(({ id, tags: names }) => names.map((name) => ({ id, name })));
  return rankItems(prepare(all, ({ name }) => ({ name })), query, CAPS.tags).map(({ id, name }) => ({
    id: `tag:${name}`, label: name, detail: id.slice(0, 10), mono: true, to: treePath(repo.repo, id),
  }));
}

function commits(repo: JumpRepo, query: string): JumpItem[] {
  const needle = query.toLowerCase();
  const byId = needle.length >= 3 ? repo.commits.filter(({ id }) => id.startsWith(needle)) : [];
  const byMessage = repo.commits.filter((commit) => !byId.includes(commit) && commit.message.toLowerCase().includes(needle));
  return [...byId, ...byMessage].slice(0, CAPS.commits).map(({ id, message }) => ({
    id: `commit:${id}`, label: message.split("\n")[0], detail: id.slice(0, 10), to: treePath(repo.repo, id),
  }));
}

function projectItem(project: Project): JumpItem {
  return {
    id: `project:${project.id}`,
    label: project.name,
    pill: project.regulation_profile ?? undefined,
    to: repoPath(project.id),
  };
}

function projects(input: JumpInput, query: string): JumpItem[] {
  if (query) {
    const prepared = prepare(input.projects, (project) => ({
      name: project.name,
      extra: `${project.description ?? ""}\n${project.regulation_profile ?? ""}`,
    }));
    return rankItems(prepared, query, CAPS.projects).map(projectItem);
  }
  const recent = input.recentProjects
    .map((id) => input.projects.find((project) => project.id === id))
    .filter((project): project is Project => Boolean(project));
  if (input.repo) return recent.filter(({ id }) => id !== input.repo!.repo).slice(0, CAPS.projects).map(projectItem);
  const rest = input.projects.filter((project) => !recent.includes(project));
  return [...recent, ...rest].slice(0, CAPS.projects).map(projectItem);
}

export function buildJumpGroups(input: JumpInput): JumpGroup[] {
  const query = input.query.trim();
  const repo = input.repo;
  const groups: JumpGroup[] = [];
  const add = (id: string, label: string, items: JumpItem[]) => {
    if (items.length > 0) groups.push({ id, label, items });
  };

  if (input.filesOnly) {
    if (repo) add("files", "Files", files(input, repo, query));
    return groups;
  }
  if (repo) {
    const pages = prepare(repo.pages, ({ label }) => ({ name: label }));
    add("pages", "Pages", rankItems(pages, query, repo.pages.length).map(({ label, to }) => ({
      id: `page:${label}`, label, to,
    })));
    add("files", query ? "Files" : "Recent files", files(input, repo, query));
    if (query) {
      add("branches", "Branches", branches(repo, query));
      add("tags", "Tags", tags(repo, query));
      add("commits", "Commits", commits(repo, query));
    }
  }
  add("projects", repo && !query ? "Recent projects" : "Projects", projects(input, query));
  if (query || !repo) {
    const actions = prepare(input.actions, ({ label }) => ({ name: label }));
    add("actions", "Actions", rankItems(actions, query, input.actions.length));
  }
  return groups;
}
