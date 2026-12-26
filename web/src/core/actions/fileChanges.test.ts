import { describe, expect, it } from "vitest";
import type { TreeEntry } from "../tree";
import {
  checkFolderFree,
  checkMoves,
  cleanPath,
  commitScope,
  copyChanges,
  copyName,
  countLabel,
  deleteChanges,
  deleteMessage,
  destination,
  moveChanges,
  moveMessage,
  movesInto,
  renameMessage,
  renameMoves,
  type FileTarget,
} from "./fileChanges";

const entry = (path: string): TreeEntry => ({ path, artifact_id: path });
const entries = ["cad/a.stl", "cad/sub/b.stl", "geometry/x.stl", "n.md"].map(entry);
const file = (path: string): FileTarget => ({ kind: "file", path, files: [entry(path)] });
const cad: FileTarget = { kind: "folder", path: "cad", files: entries.slice(0, 2) };

describe("file changes", () => {
  it("renames a file as a copy and a deletion", () => {
    expect(moveChanges(renameMoves(file("cad/a.stl"), "cad/b.stl"))).toEqual([
      { path: "cad/b.stl", text: null, source: "cad/a.stl" },
      { path: "cad/a.stl", text: null },
    ]);
  });

  it("renames every file under a folder", () => {
    expect(moveChanges(renameMoves(cad, "models/cad"))).toEqual([
      { path: "models/cad/a.stl", text: null, source: "cad/a.stl" },
      { path: "models/cad/sub/b.stl", text: null, source: "cad/sub/b.stl" },
      { path: "cad/a.stl", text: null },
      { path: "cad/sub/b.stl", text: null },
    ]);
  });

  it("moves files and folders into a folder by name", () => {
    expect(movesInto([cad, file("n.md")], "geometry")).toEqual([
      { from: "cad/a.stl", to: "geometry/cad/a.stl" },
      { from: "cad/sub/b.stl", to: "geometry/cad/sub/b.stl" },
      { from: "n.md", to: "geometry/n.md" },
    ]);
    expect(movesInto([file("cad/a.stl")], "")).toEqual([{ from: "cad/a.stl", to: "a.stl" }]);
  });

  it("duplicates without deleting and deletes without a source", () => {
    expect(copyChanges([{ from: "n.md", to: "m.md" }])).toEqual([{ path: "m.md", text: null, source: "n.md" }]);
    expect(deleteChanges(["a", "b"])).toEqual([{ path: "a", text: null }, { path: "b", text: null }]);
  });

  it("refuses taken, repeated and unchanged destinations", () => {
    expect(() => checkMoves([{ from: "n.md", to: "cad/a.stl" }], entries)).toThrow("cad/a.stl already exists.");
    expect(() => checkMoves([{ from: "a/x", to: "x" }, { from: "b/x", to: "x" }], entries)).toThrow("Two files would become x.");
    expect(() => checkMoves([{ from: "n.md", to: "n.md" }], entries)).toThrow("Nothing would change");
    expect(checkMoves([{ from: "n.md", to: "n.md" }, { from: "cad/a.stl", to: "a.stl" }], entries))
      .toEqual([{ from: "cad/a.stl", to: "a.stl" }]);
    expect(() => checkFolderFree("geometry", entries)).toThrow("Type geometry/ to move into it.");
    expect(() => checkFolderFree("geom", entries)).not.toThrow();
  });

  it("reads typed destinations", () => {
    expect(destination({ path: "cad/a.stl" }, " /geometry/ ")).toBe("geometry/a.stl");
    expect(destination({ path: "cad/a.stl" }, "/")).toBe("a.stl");
    expect(destination({ path: "cad/a.stl" }, "/cad/b.stl")).toBe("cad/b.stl");
    for (const path of ["", "a//b", "../a", "a/./b", ".talos/x", "a\\b"]) expect(() => cleanPath(path), path).toThrow();
  });

  it("names copies after what exists", () => {
    expect(copyName("cad/a.stl", entries)).toBe("cad/a-copy.stl");
    expect(copyName("cad/a.stl", [...entries, entry("cad/a-copy.stl")])).toBe("cad/a-copy2.stl");
    expect(copyName("room.cas.h5", [])).toBe("room-copy.cas.h5");
    expect(copyName("LICENSE", [])).toBe("LICENSE-copy");
  });

  it("describes the commit", () => {
    expect(renameMessage("cad/a.stl", "cad/b.stl")).toBe("Rename cad/a.stl to cad/b.stl");
    expect(renameMessage("cad/a.stl", "b.stl")).toBe("Move cad/a.stl to b.stl");
    expect(moveMessage([file("n.md")], "cad")).toBe("Move n.md to cad");
    expect(moveMessage([cad, file("n.md")], "")).toBe("Move 2 items to the top folder");
    expect(deleteMessage([cad])).toBe("Delete cad");
    expect(deleteMessage([file("n.md"), file("cad/a.stl")])).toBe("Delete 2 files");
    expect(countLabel([file("n.md")])).toBe("1 file");
    expect(commitScope("main", false)).toBe("Commits to main.");
    expect(commitScope("main", true)).toContain("project folder stay as they are");
  });
});
