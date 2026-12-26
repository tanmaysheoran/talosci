import { describe, expect, it, vi } from "vitest";
import type { FileDiff, GateEval, ParamDiff } from "../../types";
import { isMenuAction, type MenuItem } from "../menuModel";
import { fileGroupMenu, gateMenu, paramRowMenu } from "./reviewActions";

const diff: ParamDiff = {
  key_path: "flap.aoa_deg", change: "modified", old_value: 12.000000001, new_value: 14, pct_delta: 16.666666652,
};
const row = { filePath: "params/wing.yaml", fileStatus: "modified", diff };

const ids = (items: MenuItem[]) => items.map((item) => (isMenuAction(item) ? item.id : "-"));
const action = (items: MenuItem[], id: string) => items.filter(isMenuAction).find((item) => item.id === id)!;

describe("review menus", () => {
  it("orders row actions and copies numbers at full precision", () => {
    const copy = vi.fn();
    const open = vi.fn();
    const items = paramRowMenu([row], { copy, open });
    expect(ids(items)).toEqual(["open-base", "open-head", "-", "copy-key", "copy-base", "copy-head", "copy-row"]);
    void action(items, "copy-base").onSelect();
    expect(copy).toHaveBeenLastCalledWith("12.000000001", "base value");
    void action(items, "copy-row").onSelect();
    expect(copy.mock.lastCall![0].split("\t")).toEqual([
      "flap.aoa_deg", "12.000000001", "14", String(14 - 12.000000001), "16.666666652",
    ]);
    void action(items, "open-head").onSelect();
    expect(open).toHaveBeenCalledWith("params/wing.yaml", "head");
  });

  it("copies grids as JSON and explains what a missing side cannot do", () => {
    const copy = vi.fn();
    const added = {
      filePath: "new.yaml", fileStatus: "added",
      diff: { key_path: "map", change: "added" as const, new_value: [[1, 2]] },
    };
    const items = paramRowMenu([added], { copy, open: vi.fn() });
    expect(action(items, "copy-base").disabled).toBeTruthy();
    expect(action(items, "open-base").disabled).toBeTruthy();
    void action(items, "copy-head").onSelect();
    expect(copy).toHaveBeenLastCalledWith("[[1,2]]", "head value");
    expect(ids(paramRowMenu([added], { copy }))).not.toContain("open-head");
  });

  it("switches to plural copies for a selection", () => {
    const copy = vi.fn();
    const items = paramRowMenu([row, row], { copy, open: vi.fn() });
    expect(ids(items)).toEqual(["copy-keys", "copy-rows"]);
    void action(items, "copy-rows").onSelect();
    expect(copy.mock.lastCall![0].split("\n")).toHaveLength(3);
  });

  it("builds the file header menu with every row of the file", () => {
    const copy = vi.fn();
    const file: FileDiff = { path: "params/wing.yaml", status: "modified", kind: "parameters", param_diffs: [diff, diff] };
    const options = { isOpen: true, others: 1, filtering: false, toggle: vi.fn(), collapseOthers: vi.fn(), copy, open: vi.fn() };
    const items = fileGroupMenu(file, options);
    expect(ids(items)).toEqual([
      "toggle", "collapse-others", "-", "open-base", "open-head", "-", "copy-path", "copy-table",
    ]);
    expect(action(items, "toggle").label).toBe("Collapse");
    expect(action(fileGroupMenu(file, { ...options, filtering: true }), "toggle").disabled).toBeTruthy();
    expect(ids(fileGroupMenu(file, { ...options, others: 0 }))).not.toContain("collapse-others");
    void action(items, "copy-table").onSelect();
    expect(copy.mock.lastCall![0].split("\n")).toHaveLength(3);
  });

  it("copies a gate's expression and detail", () => {
    const copy = vi.fn();
    const gate: GateEval = { name: "mass", stage: "review", severity: "fail", expression: "mass < 10", status: "fail", detail: "" };
    const items = gateMenu(gate, copy);
    expect(ids(items)).toEqual(["copy-expression", "copy-detail"]);
    expect(action(items, "copy-detail").disabled).toBeTruthy();
    void action(items, "copy-expression").onSelect();
    expect(copy).toHaveBeenCalledWith("mass < 10", "expression");
  });
});
