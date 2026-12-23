import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { describe, expect, it } from "vitest";
import type { ApiClient } from "../../core/api";
import type { ThemeSpec } from "../../themes";
import { MeshMergeReview } from "./MeshMergeReview";
import {
  sortRegionsBySeverity,
  sourceColorRgb,
  validationBadgeClass,
  type MeshMergeRegion,
} from "./meshMergeTypes";

function makeRegion(id: string, severity: string): MeshMergeRegion {
  return {
    region_id: id,
    severity,
    causes: ["shared_cell_influence"],
    ours_points: [1],
    theirs_points: [2],
    divergent_points: severity === "conflict" ? [3] : [],
    agreed_points: [],
    affected_cells: [0],
    affected_patches: ["wall"],
    bounds: [
      [0, 0, 0],
      [1, 1, 1],
    ],
  };
}

describe("mesh merge review helpers", () => {
  it("offers retry for prepared snapshots and only bookkeeping after publication", () => {
    function render(status: string) {
      return renderToStaticMarkup(createElement(MeshMergeReview, {
        client: {} as ApiClient, repo: "aero", branch: "main", theme: {} as ThemeSpec,
        pending: {
          status, operation_id: "abc", generation: 2, conflicts: [],
          permissions: { can_write: true, can_approve: true, can_abort: true },
        },
        onUpdated: () => {}, ordinaryConflictCount: 0,
      }));
    }
    const prepared = render("prepared");
    expect(prepared).toContain("Retry publication");
    expect(prepared).toContain("Abort");
    const published = render("published");
    expect(published).toContain("Finish recording merge");
    expect(published).not.toContain("Abort");
    expect(published).not.toContain("Retry publication");
  });

  it("sorts regions by severity and then stable region ID", () => {
    const input = [
      makeRegion("reg-b", "agreed"),
      makeRegion("reg-z", "conflict"),
      makeRegion("reg-a", "conflict"),
      makeRegion("reg-m", "interacting_review"),
      makeRegion("reg-o", "independent_ours"),
    ];
    const sorted = sortRegionsBySeverity(input);
    expect(sorted.map((r) => r.region_id)).toEqual([
      "reg-a",
      "reg-z",
      "reg-m",
      "reg-o",
      "reg-b",
    ]);
  });

  it("never shows green validation class unless mandatory check explicitly passed", () => {
    expect(validationBadgeClass("pass")).toBe("mesh-badge-pass");
    expect(validationBadgeClass("fail")).toBe("mesh-badge-fail");
    expect(validationBadgeClass("inconclusive")).toBe("mesh-badge-warn");
    expect(validationBadgeClass(undefined)).toBe("mesh-badge-warn");
  });

  it("maps preview edit source channels to distinct ours/theirs/unresolved/base colors", () => {
    const ours = sourceColorRgb(1);
    const theirs = sourceColorRgb(2);
    const conflict = sourceColorRgb(3);
    const base = sourceColorRgb(0);
    expect(ours[2]).toBeGreaterThan(ours[0]);
    expect(theirs[1]).toBeGreaterThan(theirs[0]);
    expect(conflict[0]).toBeGreaterThan(conflict[1]);
    expect(base[0]).toBeCloseTo(0.58, 2);
  });
});
