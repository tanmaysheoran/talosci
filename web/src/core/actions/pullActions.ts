import { comparePath, pullDetailPath, runPath } from "../../app/paths";
import { menuGroups, type MenuItem } from "../menuModel";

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

export interface PullActionContext {
  repo: string;
  canChange: boolean;
  branchNames: readonly string[];
  href: (path: string) => string;
  go: (path: string) => void;
  newTab: (path: string) => void;
  copy: (text: string, what: string) => Promise<void>;
  copyTable: (pulls: PullSummary[]) => Promise<void>;
  setState: (pulls: PullSummary[], state: "open" | "closed") => Promise<void>;
}

export function pullCompareRefs(pull: PullSummary, branchNames: readonly string[]): { base: string; head: string } | null {
  const pick = (branch: string, snapshot: string | null) => (branchNames.includes(branch) ? branch : snapshot);
  const base = pick(pull.target_branch, pull.base_snapshot);
  const head = pick(pull.source_branch, pull.head_snapshot);
  return base && head ? { base, head } : null;
}

export function pullActions(pulls: PullSummary[], context: PullActionContext): MenuItem[] {
  if (pulls.length === 0) return [];
  const link = (pull: PullSummary) => context.href(pullDetailPath(context.repo, pull.number));
  const closable = context.canChange ? pulls.filter((pull) => pull.state === "open") : [];
  const reopenable = context.canChange ? pulls.filter((pull) => pull.state === "closed") : [];

  if (pulls.length > 1) {
    const count = pulls.length;
    return menuGroups(
      [
        {
          id: "copy-links",
          label: `Copy ${count} links`,
          onSelect: () => context.copy(pulls.map(link).join("\n"), `${count} links`),
        },
        {
          id: "copy-branches",
          label: `Copy ${count} source branch names`,
          onSelect: () => context.copy(pulls.map((pull) => pull.source_branch).join("\n"), `${count} branch names`),
        },
        { id: "copy-table", label: "Copy as table", onSelect: () => context.copyTable(pulls) },
      ],
      [
        closable.length > 0 && {
          id: "close",
          label: `Close ${closable.length} pull request${closable.length === 1 ? "" : "s"}…`,
          onSelect: () => context.setState(closable, "closed"),
        },
        reopenable.length > 0 && {
          id: "reopen",
          label: `Reopen ${reopenable.length} pull request${reopenable.length === 1 ? "" : "s"}…`,
          onSelect: () => context.setState(reopenable, "open"),
        },
      ],
    );
  }

  const [pull] = pulls;
  const path = pullDetailPath(context.repo, pull.number);
  const refs = pullCompareRefs(pull, context.branchNames);
  const runId = pull.latest_run?.id;
  return menuGroups(
    [
      { id: "open", label: "Open", hint: "Enter", onSelect: () => context.go(path) },
      { id: "open-tab", label: "Open in new tab", onSelect: () => context.newTab(path) },
    ],
    [
      { id: "copy-link", label: "Copy link", onSelect: () => context.copy(link(pull), "link") },
      {
        id: "copy-branch",
        label: "Copy source branch name",
        onSelect: () => context.copy(pull.source_branch, "branch name"),
      },
      { id: "copy-title", label: "Copy title", onSelect: () => context.copy(pull.title, "title") },
    ],
    [
      {
        id: "compare",
        label: "Compare changes",
        disabled: !refs && "The branches no longer exist.",
        onSelect: () => {
          if (refs) context.go(comparePath(context.repo, refs.base, refs.head));
        },
      },
      {
        id: "latest-run",
        label: "Open latest run",
        disabled: !runId && "No run for the latest revision.",
        onSelect: () => {
          if (runId) context.go(runPath(context.repo, runId));
        },
      },
    ],
    [
      closable.length > 0 && { id: "close", label: "Close", onSelect: () => context.setState(closable, "closed") },
      reopenable.length > 0 && { id: "reopen", label: "Reopen", onSelect: () => context.setState(reopenable, "open") },
    ],
  );
}
