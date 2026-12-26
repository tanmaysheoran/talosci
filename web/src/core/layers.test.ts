import { expect, it } from "vitest";
import { wrapFocusIndex } from "./layers";

it("wraps Tab only at the ends of a dialog", () => {
  expect(wrapFocusIndex(2, 3, false)).toBe(0);
  expect(wrapFocusIndex(0, 3, true)).toBe(2);
  expect(wrapFocusIndex(1, 3, false)).toBeNull();
  expect(wrapFocusIndex(-1, 3, false)).toBe(0);
  expect(wrapFocusIndex(-1, 3, true)).toBe(2);
  expect(wrapFocusIndex(0, 0, false)).toBeNull();
});
