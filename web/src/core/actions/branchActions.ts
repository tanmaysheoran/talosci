import { menuGroups, type MenuItem } from "../menuModel";
import type { BranchInfo } from "../../types";
import type { RefCommands, RefPermissions } from "./commitActions";

export interface BranchPermissions extends RefPermissions {
  restricted: boolean;
  branchNames: readonly string[];
  pendingBranches: ReadonlySet<string>;
  updatedAt: (branch: BranchInfo) => number | undefined;
}

export interface BranchCommands extends RefCommands {
  openCommits: (name: string) => void;
  openPull: (source: string, target: string) => void;
  mergeInto: (source: string, targets: string[]) => void | Promise<unknown>;
  rename: (name: string) => void | Promise<unknown>;
  remove: (name: string) => void | Promise<unknown>;
}

export function isProtectedBranch(name: string): boolean {
  return name === "main" || name === "master";
}

export function defaultBranchOrder(
  branches: readonly BranchInfo[],
  updatedAt: (branch: BranchInfo) => number | undefined,
): BranchInfo[] {
  const rank = (branch: BranchInfo) => (branch.is_current ? 0 : isProtectedBranch(branch.name) ? 1 : 2);
  return [...branches].sort((a, b) =>
    rank(a) - rank(b)
    || (updatedAt(b) ?? -Infinity) - (updatedAt(a) ?? -Infinity)
    || a.name.localeCompare(b.name, undefined, { numeric: true }));
}

export function mergeTargets(source: string, branchNames: readonly string[], restricted: boolean): string[] {
  return branchNames.filter((name) => name !== source && !(restricted && isProtectedBranch(name)));
}

export function branchComparison(
  first: BranchInfo,
  second: BranchInfo,
  { defaultBranch, updatedAt }: Pick<BranchPermissions, "defaultBranch" | "updatedAt">,
): [string, string] {
  if (first.name === defaultBranch) return [first.name, second.name];
  if (second.name === defaultBranch) return [second.name, first.name];
  return (updatedAt(second) ?? 0) < (updatedAt(first) ?? 0)
    ? [second.name, first.name]
    : [first.name, second.name];
}

export function branchMenu(
  branches: readonly BranchInfo[],
  permissions: BranchPermissions,
  commands: BranchCommands,
): MenuItem[] {
  const { defaultBranch, canOpenFiles, canCompare, canWrite, restricted, pendingBranches } = permissions;
  if (branches.length > 1) {
    const [first, second] = branches;
    return menuGroups(
      [{ id: "copy-names", label: `Copy ${branches.length} names`, onSelect: () => commands.copy(branches.map(({ name }) => name).join("\n"), `${branches.length} names`) }],
      [canCompare && branches.length === 2 && {
        id: "compare-two",
        label: "Compare the two",
        onSelect: () => commands.compare(...branchComparison(first, second, permissions)),
      }],
    );
  }
  const branch = branches[0];
  if (!branch) return [];
  const { name, target } = branch;
  const other = name !== defaultBranch;
  const mayChange = canWrite && !(restricted && isProtectedBranch(name));
  const targets = mergeTargets(name, permissions.branchNames, restricted);
  const renameBlocked = pendingBranches.size > 0 && "Finish or cancel the pending merge first.";
  const deleteBlocked = branch.is_current
    ? "This is the current branch."
    : pendingBranches.has(name) && "Resolve or cancel this branch's pending merge first.";
  return menuGroups(
    [
      canOpenFiles && { id: "open", label: "Open files", hint: "Enter", onSelect: () => commands.openFiles(name) },
      { id: "commits", label: "Commits", onSelect: () => commands.openCommits(name) },
    ],
    [
      { id: "copy-name", label: "Copy name", onSelect: () => commands.copy(name, "name") },
      { id: "copy-tip", label: "Copy tip ID", onSelect: () => commands.copy(target, "tip ID") },
    ],
    [
      canCompare && other && { id: "compare-default", label: `Compare with ${defaultBranch}`, onSelect: () => commands.compare(defaultBranch, name) },
      canCompare && { id: "compare-with", label: "Compare with…", onSelect: () => commands.compareWith(name) },
      canCompare && canWrite && other && { id: "open-pull", label: "Open pull request…", onSelect: () => commands.openPull(name, defaultBranch) },
    ],
    [
      canWrite && { id: "new-branch", label: "New branch from here…", onSelect: () => commands.newBranch(name) },
      canWrite && { id: "create-tag", label: "Create tag here…", onSelect: () => commands.createTag(name) },
      canWrite && {
        id: "merge",
        label: "Merge into…",
        disabled: targets.length === 0 && "There is no other branch you can merge into.",
        onSelect: () => commands.mergeInto(name, targets),
      },
      mayChange && { id: "rename", label: "Rename…", hint: "F2", disabled: renameBlocked, onSelect: () => commands.rename(name) },
    ],
    [mayChange && { id: "delete", label: "Delete…", danger: true, disabled: deleteBlocked, onSelect: () => commands.remove(name) }],
  );
}
