import { afterEach, describe, expect, it, vi } from "vitest";
import type { FileDiff, ParamDiff } from "../../types";
import { loadParamOrder, orderFiles, saveParamOrder, stepChange, type ParamOrder } from "./parameterOrder";

afterEach(() => vi.unstubAllGlobals());

const change = (key_path: string, pct_delta?: number): ParamDiff => ({ key_path, change: "modified", pct_delta });
const files: FileDiff[] = [
  { path: "b10.yaml", status: "modified", kind: "parameters", param_diffs: [change("w.part10", 1), change("w.part2"), change("a", -5)] },
  { path: "b2.yaml", status: "modified", kind: "parameters", param_diffs: [change("z", 50)] },
];
const keys = (order: ParamOrder) => orderFiles(files, order).map(({ file, groups }) =>
  [file.path, groups.flatMap(({ rows }) => rows.map(({ diff }) => diff.key_path))]);

describe("change ordering", () => {
  it("keeps the server order by default", () => {
    expect(keys("file")).toEqual([["b10.yaml", ["a", "w.part10", "w.part2"]], ["b2.yaml", ["z"]]]);
  });

  it("puts the largest absolute change first and unknown last", () => {
    expect(keys("change")).toEqual([["b2.yaml", ["z"]], ["b10.yaml", ["a", "w.part10", "w.part2"]]]);
  });

  it("orders names naturally", () => {
    expect(keys("name")).toEqual([["b2.yaml", ["z"]], ["b10.yaml", ["a", "w.part2", "w.part10"]]]);
  });

  it("steps through changes and wraps", () => {
    expect([stepChange(3, -1, 1), stepChange(3, -1, -1), stepChange(3, 2, 1), stepChange(3, 0, -1)]).toEqual([0, 2, 0, 2]);
    expect(stepChange(0, -1, 1)).toBeNull();
  });

  it("remembers the order and tolerates missing storage", () => {
    vi.stubGlobal("window", {});
    expect(() => saveParamOrder("name")).not.toThrow();
    expect(loadParamOrder()).toBe("file");
    let held = "";
    vi.stubGlobal("window", { localStorage: { getItem: () => held, setItem: (_: string, value: string) => { held = value; } } });
    saveParamOrder("change");
    expect(loadParamOrder()).toBe("change");
  });
});
