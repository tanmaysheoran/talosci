import { describe, expect, it } from "vitest";
import { detectOpenFoamCases, listDirectory, pathBreadcrumbs } from "./tree";

describe("tree", () => {
  const entries = [
    { path: "README.md", artifact_id: "a1" },
    { path: "talos.yaml", artifact_id: "a2" },
    { path: "cad/wing.stl", artifact_id: "a3" },
    { path: "cases/motorbike/system/controlDict", artifact_id: "a4" },
    { path: "cases/motorbike/0/U", artifact_id: "a5" },
    { path: "cases/motorbike/README.md", artifact_id: "a6" },
  ];

  it("detects OpenFOAM cases by system/controlDict", () => {
    expect([...detectOpenFoamCases(entries)]).toEqual(["cases/motorbike"]);
    expect([...detectOpenFoamCases([{ path: "system/controlDict" }])]).toEqual([""]);
  });

  it("lists root and nested directories with sorted folders, files, and readme", () => {
    const root = listDirectory(entries, "");
    expect(root.directories.map((d) => d.name)).toEqual(["cad", "cases"]);
    expect(root.files.map((f) => f.name)).toEqual(["README.md", "talos.yaml"]);
    expect(root.readmePath).toBe("README.md");
    expect(root.isOpenFoamCase).toBe(false);

    const casesDir = listDirectory(entries, "cases");
    expect(casesDir.directories).toEqual([
      { name: "motorbike", path: "cases/motorbike", isOpenFoamCase: true },
    ]);

    const motorbike = listDirectory(entries, "cases/motorbike");
    expect(motorbike.isOpenFoamCase).toBe(true);
    expect(motorbike.readmePath).toBe("cases/motorbike/README.md");
    expect(motorbike.directories.map((d) => d.name)).toEqual(["0", "system"]);
  });

  it("builds breadcrumbs for nested paths", () => {
    expect(pathBreadcrumbs("cases/motorbike/system/controlDict")).toEqual([
      { name: "cases", path: "cases" },
      { name: "motorbike", path: "cases/motorbike" },
      { name: "system", path: "cases/motorbike/system" },
      { name: "controlDict", path: "cases/motorbike/system/controlDict" },
    ]);
  });
});
