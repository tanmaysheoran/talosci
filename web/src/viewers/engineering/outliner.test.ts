import { describe, expect, it, vi } from "vitest";
import type { ScenePart } from "../../core/formatPreview";
import { menuGroups, type MenuAction } from "../../core/menuModel";
import { outlinerOrder, ROW_HEIGHT, rowSegments, scrollTopFor, SOURCE_ORDER, visibleRange } from "./outlinerRows";
import { partGroups, propertyTable, type PartCommands, type PartTarget } from "./partActions";
import { hideOtherParts, NO_PARTS } from "./partVisibility";
import { describeFailure, linkDescriptor } from "./PreviewFailure";

const part = (name: string, triangle_count: number, material?: string, id = name): ScenePart =>
  ({ id, name, material, triangle_count, first_triangle: 0 });
const parts = [part("Bolt 10", 40, "Steel"), part("bolt 2", 90, "Steel"), part("Cover", 12, "Glass"), part("Light", 0)];
const names = (query: string, column = "source", direction: "asc" | "desc" = "asc") =>
  outlinerOrder(parts, query, { column, direction }).map((index) => parts[index].name);

describe("outliner order", () => {
  it("sorts by source order, natural name and triangle count", () => {
    expect(names("")).toEqual(["Bolt 10", "bolt 2", "Cover", "Light"]);
    expect(names("", "name")).toEqual(["bolt 2", "Bolt 10", "Cover", "Light"]);
    expect(names("", "triangles", "desc")).toEqual(["bolt 2", "Bolt 10", "Cover", "Light"]);
    expect(names("", "source", "desc")).toEqual(["Light", "Cover", "bolt 2", "Bolt 10"]);
    expect(names("", "material")).toEqual(["Cover", "Bolt 10", "bolt 2", "Light"]);
  });

  it("filters by every word in the name, material or source ID", () => {
    expect(names("BOLT")).toEqual(["Bolt 10", "bolt 2"]);
    expect(names("steel 10")).toEqual(["Bolt 10"]);
    expect(names("glass")).toEqual(["Cover"]);
    expect(names("missing")).toEqual([]);
    expect(outlinerOrder([part("Body", 1, undefined, "node-7")], "node-7", SOURCE_ORDER)).toEqual([0]);
  });
});

describe("row window", () => {
  it("renders a bounded number of rows for 20,000 parts", () => {
    const middle = visibleRange(10_000 * ROW_HEIGHT, 300, 20_000);
    expect(middle).toEqual({ first: 9_990, last: 10_021 });
    const segments = rowSegments(20_000, middle, 5);
    expect(segments.filter((segment) => "row" in segment)).toHaveLength(32);
    expect(segments.slice(0, 4)).toEqual([{ gap: 5 }, { row: 5 }, { gap: 9_984 }, { row: 9_990 }]);
    expect(segments.at(-1)).toEqual({ gap: 9_979 });
    expect(segments.reduce((sum, segment) => sum + ("gap" in segment ? segment.gap : 1), 0)).toBe(20_000);
  });

  it("does not repeat a pinned row or leave gaps in a short list", () => {
    expect(rowSegments(3, visibleRange(0, 300, 3), 1)).toEqual([{ row: 0 }, { row: 1 }, { row: 2 }]);
    expect(rowSegments(0, visibleRange(0, 300, 0), -1)).toEqual([]);
    expect(rowSegments(40, { first: 0, last: 5 }, 30).slice(-3)).toEqual([{ gap: 25 }, { row: 30 }, { gap: 9 }]);
    expect(rowSegments(2, { first: 30, last: 40 }, -1)).toEqual([{ gap: 2 }]);
  });

  it("scrolls only when the row is out of view", () => {
    expect(scrollTopFor(3, 0, 300)).toBe(0);
    expect(scrollTopFor(100, 0, 280)).toBe(100 * ROW_HEIGHT - 126);
    expect(scrollTopFor(0, 900, 280)).toBe(0);
  });
});

describe("part menu", () => {
  const commands = () => ({ focus: vi.fn(), copy: vi.fn(async () => undefined), setHidden: vi.fn() }) satisfies PartCommands;
  const target = (chosen: number[], change: Partial<PartTarget> = {}): PartTarget =>
    ({ parts, chosen, hidden: NO_PARTS, hasSurface: true, hasUnassigned: false, ...change });
  const items = (at: PartTarget, run: PartCommands = commands()) => menuGroups(...partGroups(at, run));
  const labels = (at: PartTarget) => items(at).map((item) => "label" in item ? item.label : "-");
  const action = (at: PartTarget, id: string, run?: PartCommands) =>
    items(at, run).find((item): item is MenuAction => "id" in item && item.id === id)!;

  it("orders inspection, copying and visibility", () => {
    expect(labels(target([0]))).toEqual([
      "Focus", "-", "Copy name", "Copy properties", "-", "Hide", "Hide others", "Show all",
    ]);
    expect(labels(target([0, 2]))).toEqual([
      "Focus 2 parts", "-", "Copy 2 names", "Copy properties", "-", "Hide 2 parts", "Hide others", "Show all",
    ]);
    expect(labels(target([0], { hasSurface: false }))).toEqual(["Copy name", "Copy properties"]);
  });

  it("explains what is not possible yet", () => {
    expect(action(target([0]), "show-all").disabled).toBe("Nothing is hidden");
    expect(action(target([3]), "focus").disabled).toBe("This part has no surface");
    expect(action(target([3]), "hide").disabled).toBe("This part has no surface");
    const isolated = target([1], { hidden: hideOtherParts(parts.length, [1]) });
    expect(action(isolated, "hide-others").disabled).toBe("Nothing else is visible");
    expect(action(isolated, "show-all").disabled).toBe(false);
    const loose = target([1], { hidden: new Set([0, 2]), hasUnassigned: true });
    expect(action(loose, "hide-others").disabled).toBeFalsy();
    expect(action({ ...loose, hasUnassigned: false }, "hide-others").disabled).toBe("Nothing else is visible");
  });

  it("offers Show for hidden parts and acts on the whole selection", async () => {
    const run = commands();
    const hidden = target([0, 1], { hidden: new Set([0, 1]) });
    expect(labels(hidden)).toContain("Show 2 parts");
    expect(action(hidden, "focus").disabled).toBe("Show it first");
    void action(hidden, "show", run).onSelect();
    expect(run.setHidden).toHaveBeenLastCalledWith({ show: [0, 1] });

    const mixed = target([0, 1, 2, 3], { hidden: new Set([0]) });
    expect(labels(mixed)).toEqual([
      "Focus 2 parts", "-", "Copy 4 names", "Copy properties", "-", "Hide 2 parts", "Hide others", "Show all",
    ]);
    void action(mixed, "hide", run).onSelect();
    expect(run.setHidden).toHaveBeenLastCalledWith({ hide: [1, 2] });
    void action(mixed, "hide-others", run).onSelect();
    expect(run.setHidden).toHaveBeenLastCalledWith({ only: [0, 1, 2, 3] });
    void action(mixed, "focus", run).onSelect();
    expect(run.focus).toHaveBeenCalledWith([1, 2]);
    await action(mixed, "copy-name", run).onSelect();
    expect(run.copy).toHaveBeenLastCalledWith("Bolt 10\nbolt 2\nCover\nLight", "4 names");
  });

  it("copies one part as properties and several as a table", () => {
    const housing = { ...part("Housing", 1200, "Iron"), properties: { Mass: 2.5, viewport_hidden: true, Layer: null } };
    expect(propertyTable([housing])).toBe(
      "Property\tValue\nName\tHousing\nSource ID\tHousing\nMaterial\tIron\nTriangles\t1200\nMass\t2.5\nLayer\tUnspecified",
    );
    expect(propertyTable([housing, parts[3]])).toBe(
      "Name\tSource ID\tMaterial\tTriangles\tMass\tLayer\nHousing\tHousing\tIron\t1200\t2.5\tUnspecified\nLight\tLight\tUnspecified\t\t\t",
    );
  });
});

describe("preview failure", () => {
  it("leads with the reason and keeps the reader's code apart", () => {
    expect(describeFailure("no_3d_geometry: the source has no surfaces"))
      .toEqual({ reason: "The source has no surfaces.", code: "no_3d_geometry" });
    expect(describeFailure("Blender: missing DNA block.")).toEqual({ reason: "Blender: missing DNA block.", code: null });
    expect(describeFailure("")).toEqual({ reason: "The preview failed.", code: null });
  });

  it("fills the descriptor with the hash and name it already knows", () => {
    expect(JSON.parse(linkDescriptor({ path: "art/Dragon_2.6.blend", content_hash: "ab" }))).toEqual({
      schema: "talos.preview-link.v1", source_hash: "ab", glb_path: "exports/Dragon_2.6.glb",
      glb_hash: "<content_hash of the GLB>",
    });
  });
});
