import { describe, expect, it } from "vitest";
import { listDirectory, type TreeEntry } from "../../core/tree";
import { fileType, formatBytes, itemType, sizeLabel } from "./fileTypes";
import { NAME_ORDER, resolveTargets, sortListing, targetsTable } from "./listing";

const entry = (path: string, size_bytes: number | null = 1, mode = "0644"): TreeEntry =>
  ({ path, artifact_id: `id-${path}`, size_bytes, mode });

describe("sortListing", () => {
  const listing = listDirectory([
    entry("b10/x", 1), entry("b2/x", 90), entry("notes.md", 50), entry("a.stl", 700), entry("a.yaml", null), entry("z.stl", 2),
  ]);
  const names = (column: string, direction: "asc" | "desc") =>
    sortListing(listing, { column, direction }).map(({ name }) => name);

  it("keeps folders first in every order", () => {
    expect(sortListing(listing, NAME_ORDER).map(({ name }) => name)).toEqual(["b2", "b10", "a.stl", "a.yaml", "notes.md", "z.stl"]);
    expect(names("name", "desc")).toEqual(["b10", "b2", "z.stl", "notes.md", "a.yaml", "a.stl"]);
    expect(names("type", "asc")).toEqual(["b2", "b10", "notes.md", "a.stl", "z.stl", "a.yaml"]);
    expect(names("size", "desc")).toEqual(["b2", "b10", "a.stl", "notes.md", "z.stl", "a.yaml"]);
    expect(names("size", "asc")).toEqual(["b10", "b2", "z.stl", "notes.md", "a.stl", "a.yaml"]);
  });
});

describe("file types", () => {
  it("gives every 3D format a 3D icon", () => {
    for (const path of [
      "a.stl", "a.STEP", "a.iges", "a.obj", "a.ply", "a.ugrid", "a.glb", "a.blend", "a.blend1", "a.ma", "a.f3d", "a.fcstd",
      "a.sldprt", "a.wbpj", "a.cdb", "a.cas", "a.cas.h5", "a.msh.gz", "a.dat.h5", "a.p21", "a.fbx", "a.cgns", "a.sim", "a.ccm",
    ]) expect([path, fileType(path).icon]).toEqual([path, "cube"]);
  });

  it("falls back to the extension", () => {
    expect(fileType("params/wing.yaml")).toEqual({ label: "YAML", icon: "file" });
    expect(fileType("probe.xyz").label).toBe("XYZ");
    expect(fileType("Makefile").label).toBe("File");
    expect(fileType("a.constructor").label).toBe("CONSTRUCTOR");
    expect(itemType({ kind: "file", name: "l", path: "l", size: 1, entry: entry("l", 1, "120000") }).label).toBe("Symbolic link");
  });

  it("writes sizes", () => {
    expect([0, 1023, 1536, 1024 ** 2 - 1, 5 * 1024 ** 3].map(formatBytes)).toEqual(["0 B", "1023 B", "1.5 KB", "1.0 MB", "5.0 GB"]);
    expect([undefined, null, 12].map(sizeLabel)).toEqual(["", "—", "12 B"]);
  });
});

describe("targets", () => {
  const entries = [entry("cad/a.stl", 10), entry("cad/b.stl", null), entry("n.md", 3)];

  it("resolves files and folders and skips what is gone", () => {
    expect(resolveTargets(["cad", "n.md", "gone"], entries).map(({ kind, path, files }) => [kind, path, files.length]))
      .toEqual([["folder", "cad", 2], ["file", "n.md", 1]]);
  });

  it("copies as a table", () => {
    const table = targetsTable(resolveTargets(["cad", "cad/a.stl"], entries), new Map([["cad/a.stl", { owner: "bob" }]]));
    expect(table).toBe("Path\tType\tSize (bytes)\tLocked by\ncad\tFolder\t\t\ncad/a.stl\tSTL mesh\t10\tbob");
  });
});
