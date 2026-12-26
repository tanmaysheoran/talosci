import { describe, expect, it } from "vitest";
import { matchScore, prepare, rankItems } from "./rank";
import { prepareFiles } from "./results";

const ranked = (paths: string[], query: string, cap = 20) => rankItems(prepareFiles(paths), query, cap);

describe("jump ranking", () => {
  it("orders exact name, prefix, word start, substring, then subsequence", () => {
    const paths = ["w/i/n/g.txt", "a/rearwing.stl", "a/rear_wing.stl", "a/wing.yaml", "wing", "none.md"];
    expect(ranked(paths, "Wing")).toEqual(["wing", "a/wing.yaml", "a/rear_wing.stl", "a/rearwing.stl", "w/i/n/g.txt"]);
  });

  it("treats a path segment as a word start and breaks ties on the shorter path", () => {
    expect(matchScore("flap", "main.yaml", "cases/flap/main.yaml")).toBe(2);
    expect(ranked(["long/dir/case.yaml", "d/case.yaml"], "case.yaml")).toEqual(["d/case.yaml", "long/dir/case.yaml"]);
  });

  it("caps results, keeps order for an empty query and matches extra text as a substring", () => {
    expect(ranked(["b", "a", "c"], "", 2)).toEqual(["b", "a"]);
    const projects = prepare(["Wing rig"], (name) => ({ name, extra: "FSAE 2026" }));
    expect(rankItems(projects, "fsae", 5)).toEqual(["Wing rig"]);
    expect(rankItems(projects, "zzz", 5)).toEqual([]);
  });

  it("stays responsive with 10,000 files", () => {
    const paths = Array.from({ length: 10_000 }, (_, i) => `runs/case_${i % 97}/sector-${i}/forces_${i}.json`);
    const started = performance.now();
    const prepared = prepareFiles(paths);
    for (const query of ["f", "forces_999", "rsfj", "case_12/sector", "nothing-here"]) rankItems(prepared, query, 8);
    expect(performance.now() - started).toBeLessThan(1500);
    expect(rankItems(prepared, "forces_9999.json", 8)[0]).toBe("runs/case_8/sector-9999/forces_9999.json");
  });
});
