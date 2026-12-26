import { describe, expect, it, vi } from "vitest";
import { isMenuAction, type MenuItem } from "../menuModel";
import type { SnapshotLogEntry } from "../../types";
import { commitMenu, type CommitCommands, type RefPermissions } from "./commitActions";

const commit = (id: string, parents: string[] = []): SnapshotLogEntry => ({
  id, parents, message: `Message ${id}`, author: "Asha", actor_type: "human", timestamp: "2026-01-01T00:00:00Z",
  tags: [], gate_summary: { passed: 0, warned: 0, failed: 0 }, derivation_count: 0,
});
const permissions: RefPermissions = { defaultBranch: "main", canOpenFiles: true, canCompare: true, canWrite: true };
const commands = () => ({
  openFiles: vi.fn(), openChanges: vi.fn(), copy: vi.fn(async () => {}), compare: vi.fn(), compareWith: vi.fn(),
  newBranch: vi.fn(), createTag: vi.fn(), commitUrl: (id: string) => `http://host/tree/${id}`,
}) satisfies CommitCommands;
const shape = (items: MenuItem[]) => items.map((item) => (isMenuAction(item) ? item.label : "-"));
const select = (items: MenuItem[], id: string) => items.filter(isMenuAction).find((item) => item.id === id)!.onSelect();

describe("commit menu", () => {
  it("lists open, copy, compare and change actions for one commit", () => {
    const spy = commands();
    const items = commitMenu([commit("b", ["a"])], permissions, spy);
    expect(shape(items)).toEqual([
      "Browse files", "Open changes", "-", "Copy ID", "Copy message", "Copy link", "-",
      "Compare with main", "Compare with…", "-", "New branch from here…", "Create tag here…",
    ]);
    void select(items, "changes");
    void select(items, "copy-link");
    expect(spy.openChanges).toHaveBeenCalledWith("a", "b");
    expect(spy.copy).toHaveBeenCalledWith("http://host/tree/b", "link");
  });

  it("omits changes for a root commit, writes for readers and offers a filtered download", () => {
    const download = vi.fn();
    const items = commitMenu([commit("a")], { ...permissions, canWrite: false }, { ...commands(), download: () => download });
    expect(shape(items)).not.toContain("Open changes");
    expect(shape(items)).not.toContain("New branch from here…");
    expect(shape(items)).toContain("Download file");
  });

  it("uses the older of two commits as base", () => {
    const spy = commands();
    const items = commitMenu([commit("newer"), commit("older")], permissions, spy);
    expect(shape(items)).toEqual(["Copy 2 IDs", "Copy as table", "-", "Compare selected"]);
    void select(items, "compare-selected");
    expect(spy.compare).toHaveBeenCalledWith("older", "newer");
  });

  it("only copies when several are selected", () => {
    const spy = commands();
    const items = commitMenu([commit("c"), commit("b"), commit("a")], permissions, spy);
    expect(shape(items)).toEqual(["Copy 3 IDs", "Copy as table"]);
    void select(items, "copy-ids");
    expect(spy.copy).toHaveBeenCalledWith("c\nb\na", "3 IDs");
  });
});
