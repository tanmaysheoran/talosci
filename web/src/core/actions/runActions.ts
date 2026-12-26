import { runPath, treePath } from "../../app/paths";
import type { RunRecord } from "../api";
import { menuGroups, type MenuItem } from "../menuModel";

export const ACTIVE_RUN_STATES: readonly string[] = ["queued", "running"];
export const RUN_STATES: readonly string[] = [...ACTIVE_RUN_STATES, "completed", "failed", "cancelled", "interrupted"];

export interface RunActionContext {
  repo: string;
  canWrite: boolean;
  isRepoAdmin: boolean;
  username?: string;
  hasPipeline: boolean;
  href: (path: string) => string;
  go: (path: string) => void;
  newTab: (path: string) => void;
  copy: (text: string, what: string) => Promise<void>;
  copyTable: (runs: RunRecord[]) => Promise<void>;
  copyLog?: (run: RunRecord) => Promise<void>;
  runAgain?: (run: RunRecord) => void;
  cancel?: (runs: RunRecord[]) => Promise<void>;
}

export function canCancelRun(
  run: RunRecord,
  context: Pick<RunActionContext, "canWrite" | "isRepoAdmin" | "username">,
): boolean {
  return ACTIVE_RUN_STATES.includes(run.state)
    && context.canWrite
    && (context.isRepoAdmin || run.actor === context.username);
}

export function runActions(runs: RunRecord[], context: RunActionContext): MenuItem[] {
  if (runs.length === 0) return [];
  const link = (run: RunRecord) => context.href(runPath(context.repo, run.id));
  const cancel = context.cancel;
  const cancellable = cancel ? runs.filter((run) => canCancelRun(run, context)) : [];

  if (runs.length > 1) {
    const count = runs.length;
    return menuGroups(
      [
        {
          id: "copy-ids",
          label: `Copy ${count} run IDs`,
          onSelect: () => context.copy(runs.map((run) => run.id).join("\n"), `${count} run IDs`),
        },
        {
          id: "copy-links",
          label: `Copy ${count} links`,
          onSelect: () => context.copy(runs.map(link).join("\n"), `${count} links`),
        },
        { id: "copy-table", label: "Copy as table", onSelect: () => context.copyTable(runs) },
      ],
      [
        cancellable.length > 0 && {
          id: "cancel",
          label: `Cancel ${cancellable.length} run${cancellable.length === 1 ? "" : "s"}…`,
          danger: true,
          onSelect: () => cancel!(cancellable),
        },
      ],
    );
  }

  const [run] = runs;
  const path = runPath(context.repo, run.id);
  const { copyLog, runAgain } = context;
  const revision = run.rev || run.branch;
  return menuGroups(
    [
      { id: "open", label: "Open run", hint: "Enter", onSelect: () => context.go(path) },
      { id: "open-tab", label: "Open in new tab", onSelect: () => context.newTab(path) },
    ],
    [
      { id: "copy-id", label: "Copy run ID", onSelect: () => context.copy(run.id, "run ID") },
      { id: "copy-link", label: "Copy link", onSelect: () => context.copy(link(run), "link") },
    ],
    [
      {
        id: "browse",
        label: "Browse files at this revision",
        disabled: !revision && "This run has no recorded revision.",
        onSelect: () => {
          if (revision) context.go(treePath(context.repo, revision));
        },
      },
      copyLog && { id: "copy-log", label: "Copy log", onSelect: () => copyLog(run) },
    ],
    [
      context.canWrite && runAgain && run.kind !== "study" && {
        id: "run-again",
        label: "Run again…",
        disabled: !context.hasPipeline && "This repository has no talos.yaml pipeline.",
        onSelect: () => runAgain(run),
      },
    ],
    [
      cancellable.length > 0 && {
        id: "cancel",
        label: "Cancel run…",
        danger: true,
        onSelect: () => cancel!(cancellable),
      },
    ],
  );
}
