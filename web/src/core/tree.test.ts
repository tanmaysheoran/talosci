import { describe, expect, it } from "vitest";
import {
  detectOpenFoamCases,
  extensionOf,
  filesUnder,
  foldersOf,
  indexFiles,
  listDirectory,
  nearestFolder,
  pathBreadcrumbs,
  relativePath,
  searchFiles,
  type TreeEntry,
} from "./tree";

const entry = (path: string, size_bytes?: number | null): TreeEntry => ({ path, artifact_id: `id-${path}`, size_bytes });

describe("tree", () => {
  const entries = [
    entry("README.md"),
    entry("talos.yaml"),
    entry("cad/wing.stl"),
    entry("cases/motorbike/system/controlDict"),
    entry("cases/motorbike/0/U"),
    entry("cases/motorbike/README.md"),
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

    expect(listDirectory(entries, "/cases/").directories).toEqual([
      { kind: "folder", name: "motorbike", path: "cases/motorbike", fileCount: 3, size: undefined, isOpenFoamCase: true },
    ]);

    const motorbike = listDirectory(entries, "cases/motorbike");
    expect(motorbike.isOpenFoamCase).toBe(true);
    expect(motorbike.readmePath).toBe("cases/motorbike/README.md");
    expect(motorbike.directories.map((d) => d.name)).toEqual(["0", "system"]);
    expect(listDirectory(entries, "cas").files).toEqual([]);
  });

  it("orders names naturally", () => {
    const names = listDirectory([entry("part10.stl"), entry("part2.stl"), entry("Part1.stl")]).files.map((f) => f.name);
    expect(names).toEqual(["Part1.stl", "part2.stl", "part10.stl"]);
  });

  it("sums folder sizes and reports unknown and unloaded sizes apart", () => {
    const listing = listDirectory([
      entry("a/1", 10), entry("a/b/2", 5), entry("c/1", 10), entry("c/2", null), entry("d/1"), entry("d/2", null),
    ]);
    expect(listing.directories.map(({ name, size, fileCount }) => [name, size, fileCount])).toEqual([
      ["a", 15, 2], ["c", null, 2], ["d", undefined, 2],
    ]);
  });

  it("builds breadcrumbs for nested paths", () => {
    expect(pathBreadcrumbs("cases/motorbike/system/controlDict")).toEqual([
      { name: "cases", path: "cases" },
      { name: "motorbike", path: "cases/motorbike" },
      { name: "system", path: "cases/motorbike/system" },
      { name: "controlDict", path: "cases/motorbike/system/controlDict" },
    ]);
  });

  it("reads compound engineering extensions", () => {
    expect(extensionOf("flow/room.cas.h5")).toBe(".cas.h5");
    expect(extensionOf("a/wing.v2.STEP")).toBe(".step");
    expect(extensionOf("backup.tar.gz")).toBe(".tar.gz");
    expect(extensionOf("a.dir/.gitignore")).toBe("");
    expect(extensionOf("a.dir/Makefile")).toBe("");
  });

  it("finds folders and what remains of them", () => {
    expect(foldersOf(entries)).toEqual(["cad", "cases", "cases/motorbike", "cases/motorbike/0", "cases/motorbike/system"]);
    expect(filesUnder([entry("cad/a"), entry("cad2/a")], "cad").map(({ path }) => path)).toEqual(["cad/a"]);
    expect(nearestFolder(["cad/a", "x"], "cad/old/deep")).toBe("cad");
    expect(nearestFolder(["x"], "cad/old")).toBe("");
  });

  it("writes paths relative to a folder", () => {
    expect(relativePath("", "cad/a.stl")).toBe("cad/a.stl");
    expect(relativePath("cad", "cad/sub/a.stl")).toBe("sub/a.stl");
    expect(relativePath("cad/sub", "cad/a.stl")).toBe("../a.stl");
    expect(relativePath("cad/sub", "geometry/a.stl")).toBe("../../geometry/a.stl");
  });
});

describe("searchFiles", () => {
  const search = (paths: string[], query: string, folder = "") =>
    searchFiles(indexFiles(paths.map((path) => entry(path))), query, folder).map(({ path }) => path);

  it("ranks exact names, then prefixes, then names, then folders", () => {
    expect(search(["wing/readme", "old-wing.stl", "wing10.stl", "wing2.stl", "deep/wing", "tail.stl"], "Wing")).toEqual([
      "deep/wing", "wing2.stl", "wing10.stl", "old-wing.stl", "wing/readme",
    ]);
  });

  it("puts files under the current folder first within a rank", () => {
    expect(search(["a/wing.stl", "cad/x/wing.stl", "cad/wing.stl"], "wing", "cad")).toEqual([
      "cad/wing.stl", "cad/x/wing.stl", "a/wing.stl",
    ]);
  });

  it("needs every word and reads an asterisk as a gap", () => {
    const paths = ["cad/wing.stl", "cad/wing.step", "old/tail.stl"];
    expect(search(paths, "cad stl")).toEqual(["cad/wing.stl"]);
    expect(search(paths, "*.stl")).toEqual(["cad/wing.stl", "old/tail.stl"]);
    expect(search(paths, "cad/wing")).toEqual(["cad/wing.step", "cad/wing.stl"]);
    expect(search(paths, " * ")).toEqual([]);
  });

  it("stays quick on 10,000 files", () => {
    const index = indexFiles(Array.from({ length: 10_000 }, (_, n) => entry(`case${n % 50}/run${n}/part${n}.stl`)));
    const start = performance.now();
    expect(searchFiles(index, "part")).toHaveLength(10_000);
    expect(performance.now() - start).toBeLessThan(200);
  });
});
