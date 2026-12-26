import { describe, expect, it } from "vitest";
import { buildJumpGroups, prepareFiles, type JumpInput, type JumpRepo } from "./results";

const repo: JumpRepo = {
  repo: "wing",
  ref: "main",
  snapshot: "a".repeat(64),
  ready: true,
  version: 0,
  branches: [{ name: "main", target: "a".repeat(64), is_current: true }],
  commits: [{
    id: "abc123".padEnd(64, "0"), parents: [], timestamp: "", author: "Ada", actor_type: "human",
    message: "Refine flap\n\nbody", tags: ["flap-v1"], gate_summary: { passed: 0, warned: 0, failed: 0 },
    derivation_count: 0,
  }],
  pages: [{ label: "Code", to: "/wing" }, { label: "Compare", to: "/wing/compare" }],
};

const base: JumpInput = {
  query: "",
  filesOnly: false,
  repo,
  files: prepareFiles(["params/flap.yaml", "params/wing.yaml"]),
  recentFiles: ["params/wing.yaml", "gone.txt"],
  recentProjects: ["rig", "wing", "removed"],
  projects: [{ id: "wing", name: "wing" }, { id: "rig", name: "Flap rig", description: "bench" }],
  actions: [{ id: "shortcuts", label: "Keyboard shortcuts" }],
};

const shape = (input: JumpInput) =>
  buildJumpGroups(input).map((group) => [group.label, group.items.map(({ label }) => label)]);

describe("jump groups", () => {
  it("shows pages and recents for an empty query, dropping files and projects that are gone", () => {
    expect(shape(base)).toEqual([
      ["Pages", ["Code", "Compare"]],
      ["Recent files", ["params/wing.yaml"]],
      ["Recent projects", ["Flap rig"]],
    ]);
  });

  it("groups matches in a fixed order", () => {
    const groups = shape({ ...base, query: "flap" });
    expect(groups.map(([label]) => label)).toEqual(["Files", "Tags", "Commits", "Projects"]);
    expect(groups[2][1]).toEqual(["Refine flap"]);
    expect(buildJumpGroups({ ...base, query: "abc1" })[0].items[0].to).toBe(`/wing/tree/${"abc123".padEnd(64, "0")}`);
    expect(shape({ ...base, query: "main" })[0]).toEqual(["Branches", ["main"]]);
    expect(buildJumpGroups({ ...base, query: "wing.y" })[0].items[0].to).toBe("/wing/blob/main/params/wing.yaml");
  });

  it("works before the tree arrives", () => {
    expect(shape({ ...base, files: null })[1]).toEqual(["Recent files", ["params/wing.yaml", "gone.txt"]]);
    expect(shape({ ...base, files: null, query: "compare" })).toEqual([["Pages", ["Compare"]]]);
  });

  it("lists only files in files mode, recents first", () => {
    expect(shape({ ...base, filesOnly: true })).toEqual([["Files", ["params/wing.yaml", "params/flap.yaml"]]]);
  });

  it("offers only projects and actions outside a repository", () => {
    const outside = { ...base, repo: null, files: null, recentProjects: ["rig"] };
    expect(shape(outside)).toEqual([["Projects", ["Flap rig", "wing"]], ["Actions", ["Keyboard shortcuts"]]]);
    expect(shape({ ...outside, query: "bench" })).toEqual([["Projects", ["Flap rig"]]]);
  });
});
