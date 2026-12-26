import { describe, expect, it, vi } from "vitest";
import { isMenuAction, type MenuAction, type MenuItem } from "../menuModel";
import type { TreeEntry } from "../tree";
import { fileMenu, folderMenu, type FileCommands, type FileMenuContext } from "./fileActions";
import type { FileTarget } from "./fileChanges";

const entry = (path: string, mode = "0644"): TreeEntry => ({ path, artifact_id: path, mode });
const file = (path: string, mode?: string): FileTarget => ({ kind: "file", path, files: [entry(path, mode)] });
const folder = (path: string, count: number): FileTarget =>
  ({ kind: "folder", path, files: Array.from({ length: count }, (_, n) => entry(`${path}/${n}.stl`)) });

const context = (over: Partial<FileMenuContext> = {}, locked: Record<string, string> = {}): FileMenuContext => ({
  access: { state: "write" },
  locks: new Map(Object.entries(locked).map(([path, owner]) => [path, { owner, reason: "" }])),
  username: "ada",
  isAdmin: false,
  ...over,
});

const commands = (over: Partial<FileCommands> = {}): FileCommands => ({
  open: vi.fn(), openTab: vi.fn(), copyPaths: vi.fn(), copyLink: vi.fn(), copySnapshotLink: vi.fn(), copyHash: vi.fn(),
  copyTable: vi.fn(), history: vi.fn(), compare: () => vi.fn(), download: vi.fn(), lock: vi.fn(), unlock: vi.fn(),
  rename: vi.fn(), duplicate: vi.fn(), move: vi.fn(), remove: vi.fn(), uploadTo: vi.fn(), newFileIn: vi.fn(), ...over,
});

const shape = (items: MenuItem[]) => items.map((item) => (isMenuAction(item) ? item.id : "-"));
const labels = (items: MenuItem[]) => items.filter(isMenuAction).map(({ label }) => label);
const find = (items: MenuItem[], id: string) => items.filter(isMenuAction).find((item) => item.id === id) as MenuAction;

describe("fileMenu", () => {
  it("orders the actions for one file", () => {
    const items = fileMenu([file("cad/a.stl")], context(), commands());
    expect(shape(items)).toEqual([
      "open", "open-tab", "-", "copy-path", "copy-link", "copy-snapshot-link", "copy-hash", "-", "history", "compare", "-",
      "download", "-", "lock", "rename", "duplicate", "-", "delete",
    ]);
    expect(find(items, "delete").danger).toBe(true);
    expect([find(items, "rename").hint, find(items, "delete").hint]).toEqual(["F2", "Del"]);
  });

  it("orders the actions for one folder", () => {
    expect(shape(fileMenu([folder("cad", 2)], context(), commands()))).toEqual([
      "open", "-", "copy-path", "copy-link", "-", "upload", "new-file", "rename", "-", "delete",
    ]);
  });

  it("uses plural actions for several", () => {
    const run = commands();
    const items = fileMenu([file("a.stl"), file("b.stl"), file("c.stl")], context({}, { "b.stl": "ada" }), run);
    expect(labels(items)).toEqual([
      "Copy 3 paths", "Copy as table", "Download 3 files", "Lock 2 files", "Unlock 1 file",
      "Move 3 files to folder…", "Delete 3 files…",
    ]);
    void find(items, "copy-path").onSelect();
    void find(items, "lock").onSelect();
    void find(items, "unlock").onSelect();
    expect(run.copyPaths).toHaveBeenCalledWith(["a.stl", "b.stl", "c.stl"]);
    expect(run.lock).toHaveBeenCalledWith(["a.stl", "c.stl"]);
    expect(run.unlock).toHaveBeenCalledWith(["b.stl"]);
    expect(labels(fileMenu([folder("cad", 2), file("b")], context(), commands()))).toContain("Delete 2 items…");
  });

  it("leaves out changes for readers", () => {
    const access = { state: "none" } as const;
    expect(shape(fileMenu([file("a")], context({ access }), commands({ compare: undefined })))).toEqual([
      "open", "open-tab", "-", "copy-path", "copy-link", "copy-snapshot-link", "copy-hash", "-", "history", "-", "download",
    ]);
    expect(shape(fileMenu([folder("cad", 1)], context({ access }), commands()))).toEqual(["open", "-", "copy-path", "copy-link"]);
    expect(shape(fileMenu([file("a"), file("b")], context({ access }), commands({ download: undefined }))))
      .toEqual(["copy-path", "copy-table"]);
  });

  it("explains why a writer cannot change an old snapshot", () => {
    const access = { state: "blocked", reason: "Switch to a branch tip to change files." } as const;
    const items = fileMenu([file("a.stl")], context({ access }), commands());
    expect(shape(items).slice(-4)).toEqual(["-", "rename", "-", "delete"]);
    expect(find(items, "rename").disabled).toBe(access.reason);
    expect(find(items, "delete").disabled).toBe(access.reason);
    expect(shape(fileMenu([folder("cad", 1)], context({ access }), commands()))).not.toContain("upload");
  });

  it("stops at the size of one commit", () => {
    const rename = (count: number) => find(fileMenu([folder("cad", count)], context(), commands()), "rename").disabled;
    const remove = (count: number) => find(fileMenu([folder("cad", count)], context(), commands()), "delete").disabled;
    expect([rename(50), remove(100)]).toEqual([false, false]);
    expect(rename(51)).toBe("51 files. One commit can move at most 50.");
    expect(remove(101)).toBe("101 files. One commit can delete at most 100.");
    const several = [folder("cad", 21), file("x")];
    expect(find(fileMenu(several, context(), commands()), "download").disabled).toBe("Download at most 20 files at a time.");
  });

  it("refuses symbolic links", () => {
    const one = fileMenu([file("link", "120000")], context(), commands());
    for (const id of ["rename", "duplicate", "delete"]) {
      expect(find(one, id).disabled).toBe("Symbolic links can't be changed here.");
    }
    const several = fileMenu([file("a"), file("link", "120000")], context(), commands());
    expect(find(several, "move").disabled).toBe("link is a symbolic link and can't be changed here.");
  });

  it("respects locks held by someone else", () => {
    const items = fileMenu([file("a")], context({}, { a: "bob" }), commands());
    expect(shape(items)).not.toContain("lock");
    for (const id of ["unlock", "rename", "delete"]) expect(find(items, id).disabled).toBe("Locked by bob.");
    expect(find(items, "duplicate").disabled).toBe(false);

    const admin = fileMenu([file("a")], context({ isAdmin: true }, { a: "bob" }), commands());
    expect(find(admin, "unlock").disabled).toBe(false);
    expect(find(admin, "rename").disabled).toBe("Locked by bob.");

    const mine = fileMenu([file("a")], context({}, { a: "ada" }), commands());
    for (const id of ["unlock", "rename", "delete"]) expect(find(mine, id).disabled).toBe(false);
    expect(find(fileMenu([folder("cad", 2)], context({}, { "cad/1.stl": "bob" }), commands()), "delete").disabled)
      .toBe("cad/1.stl is locked by bob.");
  });

  it("offers links and history before the snapshot is read", () => {
    const pending: FileTarget = { kind: "file", path: "a.stl", files: [] };
    expect(shape(fileMenu([pending], context({ access: { state: "none" } }), commands({ open: undefined, copySnapshotLink: undefined }))))
      .toEqual(["open-tab", "-", "copy-path", "copy-link", "-", "history"]);
    expect(fileMenu([], context(), commands())).toEqual([]);
  });
});

describe("folderMenu", () => {
  const run = { newFile: vi.fn(), uploadFiles: vi.fn(), uploadFolder: vi.fn(), copyPath: vi.fn(), selectAll: vi.fn() };

  it("adds files for writers and always copies and selects", () => {
    expect(shape(folderMenu("cad", 3, { state: "write" }, run))).toEqual([
      "new-file", "upload-files", "upload-folder", "-", "copy-folder-path", "select-all",
    ]);
    expect(shape(folderMenu("", 3, { state: "none" }, run))).toEqual(["select-all"]);
    expect(folderMenu("", 0, { state: "blocked", reason: "x" }, run)).toEqual([]);
  });
});
