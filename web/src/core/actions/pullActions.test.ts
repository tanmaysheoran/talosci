import { describe, expect, it, vi } from "vitest";
import { isMenuAction, type MenuAction, type MenuItem } from "../menuModel";
import { pullActions, pullCompareRefs, type PullActionContext, type PullSummary } from "./pullActions";

const pull = (over: Partial<PullSummary> = {}): PullSummary => ({
  number: 3, title: "Thicker", description: "", source_branch: "study/a", target_branch: "main", author: "ana",
  state: "open", head_snapshot: "h", base_snapshot: "b", latest_run_id: "r1", latest_run: { id: "r1", state: "failed" },
  created_at: "2026-01-01T00:00:00Z", updated_at: "2026-01-02T00:00:00Z",
  review_summary: { approvals: [], approval_count: 0, changes_requested: [], review_count: 0 },
  mergeable: false, blockers: [],
  ...over,
});

const context = (over: Partial<PullActionContext> = {}): PullActionContext => ({
  repo: "wing",
  canChange: true,
  branchNames: ["main", "study/a"],
  href: (path) => `https://talos.test${path}`,
  go: vi.fn(),
  newTab: vi.fn(),
  copy: vi.fn(async () => {}),
  copyTable: vi.fn(async () => {}),
  setState: vi.fn(async () => {}),
  ...over,
});

const shape = (items: MenuItem[]) => items.map((item) => (isMenuAction(item) ? item.id : "-"));
const find = (items: MenuItem[], id: string) => items.filter(isMenuAction).find((item) => item.id === id) as MenuAction;

describe("pullActions", () => {
  it("orders open, copy, compare and change", () => {
    expect(shape(pullActions([pull()], context()))).toEqual([
      "open", "open-tab", "-", "copy-link", "copy-branch", "copy-title", "-", "compare", "latest-run", "-", "close",
    ]);
  });

  it("closes open, reopens closed and does neither for merged or readers", () => {
    const run = context();
    void find(pullActions([pull({ state: "closed" })], run), "reopen").onSelect();
    expect(run.setState).toHaveBeenCalledWith([expect.objectContaining({ number: 3 })], "open");
    for (const items of [
      pullActions([pull({ state: "merged" })], context()),
      pullActions([pull()], context({ canChange: false })),
    ]) {
      expect(shape(items)).not.toContain("close");
      expect(shape(items)).not.toContain("reopen");
    }
  });

  it("explains a missing run and falls back to snapshots for deleted branches", () => {
    const items = pullActions([pull({ latest_run: null })], context());
    expect(find(items, "latest-run").disabled).toBe("No run for the latest revision.");
    expect(pullCompareRefs(pull(), ["main"])).toEqual({ base: "main", head: "h" });
    expect(pullCompareRefs(pull({ head_snapshot: null }), [])).toBeNull();
  });

  it("acts on the applicable part of a selection", () => {
    const items = pullActions([pull(), pull({ number: 4, state: "closed" }), pull({ number: 5, state: "merged" })], context());
    expect(shape(items)).toEqual(["copy-links", "copy-branches", "copy-table", "-", "close", "reopen"]);
    expect(find(items, "copy-links").label).toBe("Copy 3 links");
    expect(find(items, "close").label).toBe("Close 1 pull request…");
  });
});
