import { describe, expect, it } from "vitest";
import {
  blobPath,
  comparePath,
  parseRange,
  splitRefPath,
  treePath,
} from "./paths";

describe("paths", () => {
  it("encodes each segment separately including spaces, #, %, and non-ASCII", () => {
    expect(blobPath("fsae wing", "feat/flap-up", "cad/rear wing #1 (50%) — α.stl")).toBe(
      "/fsae%20wing/blob/feat/flap-up/cad/rear%20wing%20%231%20(50%25)%20%E2%80%94%20%CE%B1.stl",
    );
    expect(treePath("wing", "a...b", "params/sub dir")).toBe(
      "/wing/tree/a...b/params/sub%20dir",
    );
    expect(comparePath("wing", "feat/flap-up", "a...b", "replay")).toBe(
      "/wing/compare/feat/flap-up...a...b?view=replay",
    );
    expect(comparePath("wing", "main", "feat/flap-up", "models")).toBe(
      "/wing/compare/main...feat/flap-up?view=models",
    );
  });

  it("splits ref and path using longest known branch prefix", () => {
    const branches = ["main", "feat/flap-up", "a...b", "release/2026/v1"];
    expect(splitRefPath(["feat", "flap-up", "params", "wing.yaml"], branches)).toEqual({
      ref: "feat/flap-up",
      path: "params/wing.yaml",
    });
    expect(splitRefPath("a...b/cad/wing.stl", branches)).toEqual({
      ref: "a...b",
      path: "cad/wing.stl",
    });
    expect(splitRefPath("release/2026/v1", branches)).toEqual({
      ref: "release/2026/v1",
      path: "",
    });
  });

  it("falls back to first segment for 64-hex commit ids or unknown refs", () => {
    const sha = "a".repeat(64);
    expect(splitRefPath([sha, "cad", "wing.stl"], ["main"])).toEqual({
      ref: sha,
      path: "cad/wing.stl",
    });
  });

  it("parses compare ranges with branches containing ... and /", () => {
    const branches = ["main", "feat/flap-up", "a...b"];
    expect(parseRange("main...a...b", branches)).toEqual({ base: "main", head: "a...b" });
    expect(parseRange("a...b...main", branches)).toEqual({ base: "a...b", head: "main" });
    expect(parseRange("feat/flap-up...a...b", branches)).toEqual({
      base: "feat/flap-up",
      head: "a...b",
    });
    const sha = "0123456789abcdef".repeat(4);
    expect(parseRange(`${sha}...a...b`, branches)).toEqual({ base: sha, head: "a...b" });
    expect(parseRange("main")).toBeNull();
  });
});
