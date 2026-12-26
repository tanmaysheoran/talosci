import { describe, expect, it } from "vitest";
import { menuGroups, placeMenu, stepIndex, typeAheadIndex, type MenuAction } from "./menuModel";

const action = (id: string): MenuAction => ({ id, label: id, onSelect: () => undefined });
const viewport = { width: 800, height: 600 };
const menu = { width: 200, height: 300 };
const point = (x: number, y: number) => ({ left: x, top: y, right: x, bottom: y });

describe("menuGroups", () => {
  it("drops absent items and empty groups and separates the rest", () => {
    const items = menuGroups(
      [false, null],
      [action("open"), undefined],
      [],
      [action("copy"), false, action("copy-id")],
      [null],
      [action("delete")],
    );
    expect(items.map((item) => ("id" in item ? item.id : "-"))).toEqual(["open", "-", "copy", "copy-id", "-", "delete"]);
  });

  it("returns nothing for groups without any item", () => {
    expect(menuGroups([], [false])).toEqual([]);
  });
});

describe("placeMenu", () => {
  it("opens down and to the right of the pointer", () => {
    expect(placeMenu(point(100, 80), menu, viewport)).toEqual({ left: 100, top: 80 });
  });

  it("flips at the right and bottom edges", () => {
    expect(placeMenu(point(790, 590), menu, viewport)).toEqual({ left: 590, top: 290 });
  });

  it("aligns to the right edge of a button that sits against the viewport", () => {
    const button = { left: 760, top: 100, right: 782, bottom: 122 };
    expect(placeMenu(button, menu, viewport)).toEqual({ left: 582, top: 122 });
  });

  it("shifts into view when neither above nor below fits", () => {
    const { top } = placeMenu(point(100, 300), { width: 200, height: 400 }, viewport);
    expect(top).toBe(194);
  });

  it("pins to the top left when the menu is larger than the viewport", () => {
    expect(placeMenu(point(700, 500), { width: 900, height: 900 }, viewport)).toEqual({ left: 6, top: 6 });
  });

  it("stays inside when the anchor has scrolled out of view", () => {
    expect(placeMenu({ left: -40, top: -60, right: 400, bottom: -30 }, menu, viewport)).toEqual({ left: 6, top: 6 });
  });
});

describe("menu keyboard", () => {
  it("wraps with the arrows and jumps with Home and End", () => {
    expect(stepIndex("ArrowDown", -1, 3)).toBe(0);
    expect(stepIndex("ArrowUp", -1, 3)).toBe(2);
    expect(stepIndex("ArrowDown", 2, 3)).toBe(0);
    expect(stepIndex("ArrowUp", 0, 3)).toBe(2);
    expect(stepIndex("Home", 2, 3)).toBe(0);
    expect(stepIndex("End", 0, 3)).toBe(2);
    expect(stepIndex("a", 0, 3)).toBeNull();
    expect(stepIndex("ArrowDown", -1, 0)).toBeNull();
  });

  it("finds items by typing, cycling on a repeated letter", () => {
    const labels = ["Open", "Copy path", "Copy link", "Compare", "Delete"];
    expect(typeAheadIndex(labels, "c", -1)).toBe(1);
    expect(typeAheadIndex(labels, "c", 1)).toBe(2);
    expect(typeAheadIndex(labels, "ccc", 3)).toBe(1);
    expect(typeAheadIndex(labels, "copy l", 1)).toBe(2);
    expect(typeAheadIndex(labels, "com", 1)).toBe(3);
    expect(typeAheadIndex(labels, "x", 0)).toBeNull();
  });
});
