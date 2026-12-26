import { describe, expect, it, vi } from "vitest";
import { isMenuAction, type MenuItem } from "../menuModel";
import type { BranchInfo } from "../../types";
import { branchMenu, defaultBranchOrder, type BranchCommands, type BranchPermissions } from "./branchActions";

const branch = (name: string, is_current = false): BranchInfo => ({ name, target: `tip-${name}`, is_current });
const times: Record<string, number> = { main: 30, wing: 20, nose: 40, "part2": 5, "part10": 5 };
const permissions: BranchPermissions = {
  defaultBranch: "main",
  canOpenFiles: true,
  canCompare: true,
  canWrite: true,
  restricted: false,
  branchNames: ["main", "wing", "nose"],
  pendingBranches: new Set(),
  updatedAt: ({ name }) => times[name],
};
const commands = () => ({
  openFiles: vi.fn(), openCommits: vi.fn(), copy: vi.fn(async () => {}), compare: vi.fn(), compareWith: vi.fn(),
  openPull: vi.fn(), newBranch: vi.fn(), createTag: vi.fn(), mergeInto: vi.fn(), rename: vi.fn(), remove: vi.fn(),
}) satisfies BranchCommands;
const shape = (items: MenuItem[]) => items.map((item) => (isMenuAction(item) ? item.label : "-"));
const find = (items: MenuItem[], id: string) => items.filter(isMenuAction).find((item) => item.id === id);

describe("branch menu", () => {
  it("orders open, copy, compare, change and destructive last", () => {
    expect(shape(branchMenu([branch("wing")], permissions, commands()))).toEqual([
      "Open files", "Commits", "-", "Copy name", "Copy tip ID", "-",
      "Compare with main", "Compare with…", "Open pull request…", "-",
      "New branch from here…", "Create tag here…", "Merge into…", "Rename…", "-", "Delete…",
    ]);
  });

  it("omits writes for readers and comparisons in the demo", () => {
    const items = branchMenu([branch("wing")], { ...permissions, canWrite: false, canCompare: false, canOpenFiles: false }, commands());
    expect(shape(items)).toEqual(["Commits", "-", "Copy name", "Copy tip ID"]);
  });

  it("hides changes to main from non-administrators", () => {
    const labels = shape(branchMenu([branch("main")], { ...permissions, restricted: true }, commands()));
    expect(labels).not.toContain("Rename…");
    expect(labels).not.toContain("Delete…");
    expect(labels).toContain("Merge into…");
    const spy = commands();
    void find(branchMenu([branch("wing")], { ...permissions, restricted: true }, spy), "merge")!.onSelect();
    expect(spy.mergeInto).toHaveBeenCalledWith("wing", ["nose"]);
  });

  it("says why the current branch and pending merges block changes", () => {
    expect(find(branchMenu([branch("wing", true)], permissions, commands()), "delete")!.disabled)
      .toBe("This is the current branch.");
    const pending = { ...permissions, pendingBranches: new Set(["wing"]) };
    const items = branchMenu([branch("wing")], pending, commands());
    expect(find(items, "delete")!.disabled).toContain("pending merge");
    expect(find(items, "rename")!.disabled).toContain("pending merge");
    expect(find(branchMenu([branch("nose")], pending, commands()), "delete")!.disabled).toBeFalsy();
  });

  it("compares two branches with the default or older one as base", () => {
    const spy = commands();
    const items = branchMenu([branch("nose"), branch("wing")], permissions, spy);
    expect(shape(items)).toEqual(["Copy 2 names", "-", "Compare the two"]);
    void find(items, "compare-two")!.onSelect();
    expect(spy.compare).toHaveBeenLastCalledWith("wing", "nose");
    void find(branchMenu([branch("nose"), branch("main")], permissions, spy), "compare-two")!.onSelect();
    expect(spy.compare).toHaveBeenLastCalledWith("main", "nose");
    expect(shape(branchMenu([branch("main"), branch("wing"), branch("nose")], permissions, spy))).toEqual(["Copy 3 names"]);
  });

  it("orders current, then main, then most recently updated", () => {
    const names = defaultBranchOrder(
      [branch("part10"), branch("wing"), branch("main"), branch("part2"), branch("nose"), branch("lost"), branch("topic", true)],
      permissions.updatedAt,
    ).map(({ name }) => name);
    expect(names).toEqual(["topic", "main", "nose", "wing", "part2", "part10", "lost"]);
  });
});
