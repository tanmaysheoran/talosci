import type { Project, RunRecord } from "../../core/api";
import type { SortState, SortValue } from "../../core/sorting";
import type { PullSummary } from "../../core/actions/pullActions";

type Columns<T> = Record<string, (row: T) => SortValue>;

export const PROJECT_SORT: SortState = { column: "updated", direction: "desc" };
export const PULL_SORT: SortState = { column: "updated", direction: "desc" };
export const RUN_SORT: SortState = { column: "started", direction: "desc" };

function time(value?: string | null): number | null {
  const parsed = value ? Date.parse(value) : Number.NaN;
  return Number.isNaN(parsed) ? null : parsed;
}

function gateRank(project: Project): number | null {
  const summary = project.latest_snapshot?.gate_summary;
  if (!summary) return null;
  if (summary.failed) return 0;
  if (summary.warned) return 1;
  return summary.passed ? 2 : null;
}

export const projectColumns: Columns<Project> = {
  name: (project) => project.name,
  regulation: (project) => project.regulation_profile || null,
  role: (project) => project.role,
  commit: (project) => (project.error ? null : project.latest_snapshot?.message),
  gates: gateRank,
  branches: (project) => project.branch_count,
  run: (project) => project.last_run?.state,
  updated: (project) => time(project.updated_at),
};

export const pullColumns: Columns<PullSummary> = {
  title: (pull) => pull.number,
  state: (pull) => pull.state,
  branches: (pull) => `${pull.source_branch} ${pull.target_branch}`,
  author: (pull) => pull.author,
  checks: (pull) => pull.latest_run?.state,
  approvals: (pull) => pull.review_summary.approval_count,
  updated: (pull) => time(pull.updated_at),
};

export function runTitle(run: RunRecord): string {
  return run.title || `${run.kind === "study" ? "Study" : "Pipeline"} · ${run.profile}`;
}

export function runRef(run: RunRecord): string {
  return run.branch || (run.rev ? run.rev.slice(0, 8) : "working");
}

export const runColumns: Columns<RunRecord> = {
  state: (run) => run.state,
  run: runTitle,
  profile: (run) => run.profile,
  ref: runRef,
  actor: (run) => run.actor,
  started: (run) => time(run.started_at ?? run.created_at),
  duration: (run) => run.duration_seconds,
  atr: (run) => run.atr_units,
};

export function filterProjects(projects: Project[], filter: string): Project[] {
  const query = filter.trim().toLowerCase();
  if (!query) return projects;
  return projects.filter((project) => [project.name, project.description, project.regulation_profile]
    .some((value) => value?.toLowerCase().includes(query)));
}

export function filterRuns(runs: RunRecord[], state: string, filter: string): RunRecord[] {
  const query = filter.trim().toLowerCase();
  return runs.filter((run) => (!state || run.state === state)
    && (!query || [runTitle(run), run.id, run.profile, runRef(run), run.actor]
      .some((value) => value.toLowerCase().includes(query))));
}
