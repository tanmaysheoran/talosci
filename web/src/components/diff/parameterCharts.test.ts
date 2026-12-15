import { describe, expect, it } from "vitest";
import type { FileDiff } from "../../types";
import { extractParameterImpact } from "./ParameterCharts";

describe("extractParameterImpact", () => {
  it("extracts scalar and 2D grid diffs with humanized labels and inputs sorted first", () => {
    const inputs: FileDiff[] = [
      {
        path: "params/wing.yaml",
        status: "modified",
        kind: "yaml",
        param_diffs: [
          {
            key_path: "flap.aoa_deg",
            change: "modified",
            old_value: 18,
            new_value: 24,
            numeric_delta: 6,
            pct_delta: 33.333,
          },
        ],
      },
    ];
    const outputs: FileDiff[] = [
      {
        path: "build/aero_map.json",
        status: "modified",
        kind: "json",
        param_diffs: [
          {
            key_path: "cd",
            change: "modified",
            old_value: 0.65534,
            new_value: 0.66241,
            numeric_delta: 0.00707,
            pct_delta: 1.078,
          },
          {
            key_path: "cd_grid",
            change: "modified",
            old_value: [
              [0.655, 0.656],
              [0.655, 0.656],
            ],
            new_value: [
              [0.662, 0.663],
              [0.662, 0.663],
            ],
          },
        ],
      },
    ];

    const { items, grids } = extractParameterImpact(inputs, outputs);
    expect(grids).toHaveLength(1);
    expect(grids[0].shortLabel).toBe("CD grid");
    expect(items).toHaveLength(3);
    expect(items[0].section).toBe("input");
    expect(items[0].label).toBe("Flap · AoA (°)");
    expect(items[1].section).toBe("output");
    expect(items.some((i) => i.kind === "grid" && i.label === "CD grid (mean)")).toBe(true);
  });

  it("disambiguates identically named grids from different files", () => {
    const outputs: FileDiff[] = [
      {
        path: "build/aero_map.json",
        status: "modified",
        kind: "json",
        param_diffs: [
          { key_path: "cd_grid", change: "modified", old_value: [[0.6, 0.6]], new_value: [[0.65, 0.65]] },
        ],
      },
      {
        path: "build/aero_polar.json",
        status: "modified",
        kind: "json",
        param_diffs: [
          { key_path: "cd_grid", change: "modified", old_value: [[0.09, 0.09]], new_value: [[0.11, 0.11]] },
        ],
      },
    ];

    const { grids, items } = extractParameterImpact([], outputs);
    expect(grids.map((g) => g.shortLabel)).toEqual([
      "CD grid (Full car)",
      "CD grid (Wing polar)",
    ]);
    expect(items.map((i) => i.label)).toEqual([
      "CD grid (mean) · Wing polar",
      "CD grid (mean) · Full car",
    ]);
  });
});
