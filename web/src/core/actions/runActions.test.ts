import { describe, expect, it, vi } from "vitest";
import type { RunRecord } from "../api";
import { isMenuAction, type MenuAction, type MenuItem } from "../menuModel";
import { runActions, type RunActionContext } from "./runActions";

const run = (over: Partial<RunRecord> = {}): RunRecord => ({
  id: "run-1", profile: "fast", state: "running", rev: "a".repeat(64), actor: "ana", ...over,
});

const context = (over: Partial<RunActionContext> = {}): RunActionContext => ({
  repo: "wing",
  canWrite: true,
  isRepoAdmin: false,
  username: "ana",
  hasPipeline: true,
  href: (path) => path,
  go: vi.fn(),
  newTab: vi.fn(),
  copy: vi.fn(async () => {}),
  copyTable: vi.fn(async () => {}),
  copyLog: vi.fn(async () => {}),
  runAgain: vi.fn(),
  cancel: vi.fn(async () => {}),
  ...over,
});

const shape = (items: MenuItem[]) => items.map((item) => (isMenuAction(item) ? item.id : "-"));
const find = (items: MenuItem[], id: string) => items.filter(isMenuAction).find((item) => item.id === id) as MenuAction;

describe("runActions", () => {
  it("orders open, copy, inspect, change and cancel", () => {
    const items = runActions([run()], context());
    expect(shape(items)).toEqual([
      "open", "open-tab", "-", "copy-id", "copy-link", "-", "browse", "copy-log", "-", "run-again", "-", "cancel",
    ]);
    expect(find(items, "cancel").danger).toBe(true);
  });

  it("cancels only active runs the user may cancel", () => {
    for (const state of ["completed", "failed", "cancelled", "interrupted"]) {
      expect(shape(runActions([run({ state })], context()))).not.toContain("cancel");
    }
    expect(shape(runActions([run({ state: "queued" })], context()))).toContain("cancel");
    expect(shape(runActions([run({ actor: "bo" })], context()))).not.toContain("cancel");
    expect(shape(runActions([run({ actor: "bo" })], context({ isRepoAdmin: true })))).toContain("cancel");
    expect(shape(runActions([run()], context({ canWrite: false })))).not.toContain("cancel");
  });

  it("hides run again from readers and studies and explains a missing pipeline", () => {
    expect(shape(runActions([run()], context({ canWrite: false })))).not.toContain("run-again");
    expect(shape(runActions([run({ kind: "study" })], context()))).not.toContain("run-again");
    expect(find(runActions([run()], context({ hasPipeline: false })), "run-again").disabled)
      .toBe("This repository has no talos.yaml pipeline.");
    expect(find(runActions([run({ rev: null })], context()), "browse").disabled)
      .toBe("This run has no recorded revision.");
  });

  it("uses plural copy actions and cancels only the active part of a selection", () => {
    const actions = context();
    const items = runActions([run(), run({ id: "run-2", state: "failed" })], actions);
    expect(shape(items)).toEqual(["copy-ids", "copy-links", "copy-table", "-", "cancel"]);
    expect(find(items, "copy-ids").label).toBe("Copy 2 run IDs");
    expect(find(items, "cancel").label).toBe("Cancel 1 run…");
    void find(items, "cancel").onSelect();
    expect(actions.cancel).toHaveBeenCalledWith([expect.objectContaining({ id: "run-1" })]);
  });
});
