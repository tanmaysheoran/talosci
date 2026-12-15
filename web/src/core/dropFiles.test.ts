import { describe, expect, it } from "vitest";
import { extractDroppedFiles, isJunkPath } from "./dropFiles";

describe("dropFiles", () => {
  it("filters junk files", () => {
    expect(isJunkPath(".DS_Store")).toBe(true);
    expect(isJunkPath("__MACOSX/._wing.stl")).toBe(true);
    expect(isJunkPath("cad/._wing.stl")).toBe(true);
    expect(isJunkPath("cad/Thumbs.db")).toBe(true);
    expect(isJunkPath("cad/wing.stl")).toBe(false);
  });

  it("synchronously reads webkitGetAsEntry and loops readEntries until empty", async () => {
    let entriesRead = 0;
    const fakeFile = new File(["mesh"], "wing.stl");
    const fakeDict = new File(["dict"], "controlDict");
    const junk = new File(["x"], ".DS_Store");

    const dirEntry = {
      isFile: false,
      isDirectory: true,
      name: "case",
      createReader: () => ({
        readEntries: (cb: (entries: unknown[]) => void) => {
          entriesRead += 1;
          if (entriesRead === 1) {
            cb([
              { isFile: true, isDirectory: false, name: "wing.stl", file: (ok: (f: File) => void) => ok(fakeFile) },
              { isFile: true, isDirectory: false, name: ".DS_Store", file: (ok: (f: File) => void) => ok(junk) },
            ]);
          } else if (entriesRead === 2) {
            cb([
              { isFile: true, isDirectory: false, name: "controlDict", file: (ok: (f: File) => void) => ok(fakeDict) },
            ]);
          } else {
            cb([]);
          }
        },
      }),
    };

    const dt = {
      items: [
        { kind: "file", webkitGetAsEntry: () => dirEntry },
      ],
      files: [],
    } as unknown as DataTransfer;

    const result = await extractDroppedFiles(dt);
    expect(entriesRead).toBe(3);
    expect(result.map((r) => r.path)).toEqual(["case/wing.stl", "case/controlDict"]);
  });
});
