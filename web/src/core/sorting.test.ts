import { afterEach, describe, expect, it, vi } from "vitest";
import { loadSort, naturalCompare, nextSort, parseSort, saveSort, sortRows, type SortState } from "./sorting";

afterEach(() => vi.unstubAllGlobals());

const rows = [
  { name: "part10", size: 5 },
  { name: "Part2", size: null },
  { name: "part1", size: 5 },
  { name: "part2b", size: 1 },
];
const columns = {
  name: (row: (typeof rows)[number]) => row.name,
  size: (row: (typeof rows)[number]) => row.size,
};
const names = (sort: SortState) => sortRows(rows, sort, columns).map(({ name }) => name);

describe("naturalCompare", () => {
  it("orders numbers by value and ignores case", () => {
    expect(["part10", "Part2", "part1"].sort(naturalCompare)).toEqual(["part1", "Part2", "part10"]);
    expect(naturalCompare("WING", "wing")).toBe(0);
  });
});

describe("sortRows", () => {
  it("sorts text naturally in both directions without touching the input", () => {
    const before = [...rows];
    expect(names({ column: "name", direction: "asc" })).toEqual(["part1", "Part2", "part2b", "part10"]);
    expect(names({ column: "name", direction: "desc" })).toEqual(["part10", "part2b", "Part2", "part1"]);
    expect(rows).toEqual(before);
  });

  it("keeps missing values last and equal rows in their original order both ways", () => {
    expect(names({ column: "size", direction: "asc" })).toEqual(["part2b", "part10", "part1", "Part2"]);
    expect(names({ column: "size", direction: "desc" })).toEqual(["part10", "part1", "part2b", "Part2"]);
  });

  it("treats NaN as missing", () => {
    const values = [Number.NaN, 2, undefined, 1];
    expect(sortRows(values, { column: "v", direction: "desc" }, { v: (value) => value }).slice(0, 2)).toEqual([2, 1]);
  });

  it("leaves the order alone for a column it does not know", () => {
    expect(names({ column: "constructor", direction: "asc" })).toEqual(rows.map(({ name }) => name));
  });
});

describe("remembered sort", () => {
  const initial: SortState = { column: "updated", direction: "desc" };

  it("flips the active column and starts another one at its default", () => {
    const byName = nextSort(initial, "name", initial);
    expect(byName).toEqual({ column: "name", direction: "asc" });
    expect(nextSort(byName, "name", initial)).toEqual({ column: "name", direction: "desc" });
    expect(nextSort(byName, "updated", initial)).toEqual(initial);
  });

  it("round-trips through storage", () => {
    const stored: Record<string, string> = {};
    vi.stubGlobal("window", { localStorage: {
      getItem: (key: string) => stored[key] ?? null,
      setItem: (key: string, value: string) => { stored[key] = value; },
    } });
    expect(loadSort("files", initial)).toBe(initial);
    saveSort("files", { column: "name", direction: "asc" });
    expect(Object.keys(stored)).toEqual(["talosci-sort:files"]);
    expect(loadSort("files", initial)).toEqual({ column: "name", direction: "asc" });
    expect(loadSort("runs", initial)).toBe(initial);
  });

  it.each(["", "{", "null", "7", "[]", '{"column":"name"}', '{"column":3,"direction":"asc"}', '{"column":"name","direction":"up"}'])(
    "falls back when storage holds %j",
    (saved) => expect(parseSort(saved)).toBeNull(),
  );

  it("falls back when storage is blocked", () => {
    vi.stubGlobal("window", { get localStorage() { throw new Error("blocked"); } });
    expect(loadSort("files", initial)).toBe(initial);
    expect(() => saveSort("files", initial)).not.toThrow();
  });
});
