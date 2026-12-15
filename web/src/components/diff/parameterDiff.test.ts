import { describe, expect, it } from "vitest";
import type { FileDiff, ParamDiff } from "../../types";
import {
  barFraction,
  classify,
  diffRecords,
  filterDiffs,
  formatPair,
  formatPct,
  gridDelta,
  groupByPrefix,
  isNegligible,
  splitFiles,
  tintBucket,
} from "./parameterDiff";

function makeDiff(partial: Partial<ParamDiff> & { key_path: string }): ParamDiff {
  return {
    change: "modified",
    ...partial,
  };
}

describe("parameterDiff helpers", () => {
  it("splits files into inputs and build/ outputs keeping order", () => {
    const files: FileDiff[] = [
      { path: "build/aero_map.json", status: "modified", kind: "json", param_diffs: [makeDiff({ key_path: "a" })] },
      { path: "params/wing.yaml", status: "modified", kind: "yaml", param_diffs: [makeDiff({ key_path: "b" })] },
      { path: "build/empty.json", status: "modified", kind: "json", param_diffs: [] },
      { path: "build/lap_results.json", status: "modified", kind: "json", param_diffs: [makeDiff({ key_path: "c" })] },
    ];
    const { inputs, outputs } = splitFiles(files);
    expect(inputs.map((f) => f.path)).toEqual(["params/wing.yaml"]);
    expect(outputs.map((f) => f.path)).toEqual(["build/aero_map.json", "build/lap_results.json"]);
  });

  it("groups by prefix when shared by 2+ rows, puts singletons and $ in root", () => {
    const diffs: ParamDiff[] = [
      makeDiff({ key_path: "circuits.monaco.lap_time_s" }),
      makeDiff({ key_path: "circuits.monaco.max_lat_g" }),
      makeDiff({ key_path: "circuits.monza.lap_time_s" }),
      makeDiff({ key_path: "circuits.monza.max_lat_g" }),
      makeDiff({ key_path: "solo.only_one" }),
      makeDiff({ key_path: "weighted_lap_time_s" }),
      makeDiff({ key_path: "$" }),
    ];
    const groups = groupByPrefix(diffs);
    expect(groups.map((g) => g.prefix)).toEqual([null, "circuits.monaco", "circuits.monza"]);
    expect(groups[0].rows.map((r) => r.leaf)).toEqual(["solo.only_one", "weighted_lap_time_s", "(root)"]);
    expect(groups[1].rows.map((r) => r.leaf)).toEqual(["lap_time_s", "max_lat_g"]);
    expect(groups[2].rows.map((r) => r.leaf)).toEqual(["lap_time_s", "max_lat_g"]);
  });

  it("classifies scalar, vector, grid, records, structured, and mismatched shapes", () => {
    expect(classify(makeDiff({ key_path: "a", old_value: 1, new_value: 2 }))).toBe("scalar");
    expect(classify(makeDiff({ key_path: "a", change: "added", new_value: 2 }))).toBe("scalar");
    expect(classify(makeDiff({ key_path: "v", old_value: [1, 2, 3], new_value: [1.1, 2.1, 3.1] }))).toBe("vector");
    expect(classify(makeDiff({ key_path: "v5", old_value: [1, 2, 3, 4, 5], new_value: [1, 2, 3, 4, 6] }))).toBe("structured");
    expect(classify(makeDiff({ key_path: "vmis", old_value: [1, 2], new_value: [1, 2, 3] }))).toBe("structured");
    expect(classify(makeDiff({ key_path: "g", old_value: [[1, 2], [3, 4]], new_value: [[1, 3], [3, 5]] }))).toBe("grid");
    expect(classify(makeDiff({ key_path: "gmis", old_value: [[1, 2]], new_value: [[1, 2], [3, 4]] }))).toBe("structured");
    expect(classify(makeDiff({ key_path: "r", old_value: [{ x: 1 }], new_value: [{ x: 2 }] }))).toBe("records");
    expect(classify(makeDiff({ key_path: "rmis", old_value: [{ x: 1 }], new_value: [{ x: 1 }, { x: 2 }] }))).toBe("structured");
    expect(classify(makeDiff({ key_path: "o", old_value: { a: 1 }, new_value: { a: 2 } }))).toBe("structured");
  });

  it("formats close numeric pairs with enough precision to distinguish them", () => {
    const [a, b] = formatPair(1169299.539893, 1169299.548564);
    expect(a).not.toBe(b);
    expect(a).toBe("1169299.54");
    expect(b).toBe("1169299.55");
    expect(formatPair(10, 26)).toEqual(["10", "26"]);
    expect(formatPair(5, 5)).toEqual(["5", "5"]);
  });

  it("formats percentages across thresholds without printing 0.0% for tiny non-zero changes", () => {
    expect(formatPct(160)).toBe("+160.0%");
    expect(formatPct(-23.34)).toBe("-23.3%");
    expect(formatPct(0.05)).toBe("+0.050%");
    expect(formatPct(-0.001)).toBe("-0.001%");
    expect(formatPct(0.000001)).toBe("+<0.001%");
    expect(formatPct(-0.0002)).toBe("-<0.001%");
    expect(formatPct(0)).toBe("0.0%");
  });

  it("computes bar fractions and clipping against capped maxAbsPct", () => {
    expect(barFraction(160, 160)).toEqual({ fraction: 1, clipped: true });
    expect(barFraction(50, 160)).toEqual({ fraction: 0.5, clipped: false });
    expect(barFraction(-25, 50)).toEqual({ fraction: 0.5, clipped: false });
    expect(barFraction(0, 0)).toEqual({ fraction: 0, clipped: false });
  });

  it("computes gridDelta and tintBucket", () => {
    const { delta, mean, maxAbs } = gridDelta([[1, 2], [3, 4]], [[2, 2], [1, 4]]);
    expect(delta).toEqual([[1, 0], [-2, 0]]);
    expect(mean).toBeCloseTo(-0.25);
    expect(maxAbs).toBe(2);
    expect(tintBucket(0, 2)).toBe(0);
    expect(tintBucket(2, 2)).toBe(5);
    expect(tintBucket(-0.2, 2)).toBe(-1);
  });

  it("detects changed columns and cells in record arrays", () => {
    const res = diffRecords(
      [{ ride_height_mm: 20, cd: 0.5, cl: -2.0 }, { ride_height_mm: 30, cd: 0.48, cl: -1.9 }],
      [{ ride_height_mm: 20, cd: 0.55, cl: -2.0 }, { ride_height_mm: 30, cd: 0.52, cl: -2.1 }],
    );
    expect(res.columns).toEqual(["ride_height_mm", "cd", "cl"]);
    expect([...res.changedColumns]).toEqual(["cd", "cl"]);
    expect(res.cells[0][0].changed).toBe(false);
    expect(res.cells[0][1]).toEqual({ old: 0.5, new: 0.55, changed: true });
  });

  it("filters diffs by query and hideNegligible", () => {
    const files: FileDiff[] = [
      {
        path: "params/wing.yaml",
        status: "modified",
        kind: "yaml",
        param_diffs: [
          makeDiff({ key_path: "flap.aoa_deg", pct_delta: 160 }),
          makeDiff({ key_path: "metrics.surface_area_mm2", pct_delta: 0.000001 }),
        ],
      },
    ];
    expect(isNegligible(files[0].param_diffs![1])).toBe(true);
    expect(isNegligible(files[0].param_diffs![0])).toBe(false);

    const byQuery = filterDiffs(files, "aoa", false);
    expect(byQuery).toHaveLength(1);
    expect(byQuery[0].param_diffs?.map((d) => d.key_path)).toEqual(["flap.aoa_deg"]);

    const byHumanLabel = filterDiffs(files, "angle of attack", false);
    expect(byHumanLabel).toHaveLength(1);
    expect(byHumanLabel[0].param_diffs?.map((d) => d.key_path)).toEqual(["flap.aoa_deg"]);

    const withoutNeg = filterDiffs(files, "", true);
    expect(withoutNeg[0].param_diffs?.map((d) => d.key_path)).toEqual(["flap.aoa_deg"]);
  });
});
