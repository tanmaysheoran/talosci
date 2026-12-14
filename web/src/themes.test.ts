import { afterEach, expect, it, vi } from "vitest";
import { loadSavedTheme, THEME_LIST } from "./themes";

afterEach(() => vi.unstubAllGlobals());

it("offers Obsidian and Light", () => {
  expect(THEME_LIST.map(({ label }) => label)).toEqual(["Obsidian", "Light"]);
});

it.each([
  ["daylight", "daylight"],
  ["pitwall", "obsidian"],
  ["blueprint", "obsidian"],
  [null, "obsidian"],
])("loads the correct theme for a stored value of %s", (stored, expected) => {
  vi.stubGlobal("window", { localStorage: { getItem: () => stored } });
  expect(loadSavedTheme()).toBe(expected);
});
