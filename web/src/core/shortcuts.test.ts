import { describe, expect, it } from "vitest";
import { comboLabel, matchesStep, parseCombo, resolvePress, type KeyPress } from "./shortcuts";

const press = (key: string, held: Partial<KeyPress> = {}): KeyPress =>
  ({ key, ctrlKey: false, metaKey: false, shiftKey: false, altKey: false, ...held });
const matches = (combo: string, event: KeyPress, mac = false) => matchesStep(parseCombo(combo)[0], event, mac);

describe("matching", () => {
  it("reads mod as Ctrl, or Cmd on macOS", () => {
    expect(matches("mod+k", press("k", { ctrlKey: true }))).toBe(true);
    expect(matches("mod+k", press("k", { metaKey: true }))).toBe(false);
    expect(matches("mod+k", press("k", { metaKey: true }), true)).toBe(true);
    expect(matches("mod+k", press("k", { ctrlKey: true }), true)).toBe(false);
    expect(matches("k", press("k", { ctrlKey: true }))).toBe(false);
  });

  it("accepts symbols that need Shift on some layouts but not shifted letters", () => {
    expect(matches("?", press("?", { shiftKey: true }))).toBe(true);
    expect(matches("/", press("/", { shiftKey: true }))).toBe(true);
    expect(matches("g", press("G", { shiftKey: true }))).toBe(false);
    expect(matches("g", press("G"))).toBe(true);
    expect(matches("mod+shift+p", press("P", { ctrlKey: true, shiftKey: true }))).toBe(true);
    expect(matches("F2", press("F2", { shiftKey: true }))).toBe(false);
    expect(matches("esc", press("Escape"))).toBe(true);
  });
});

describe("sequences", () => {
  const entries = ["g c", "g p", "/", "c"].map(parseCombo);

  it("completes a two-key sequence inside one second", () => {
    const first = resolvePress(entries, press("g"), null, 0, false);
    expect(first.match).toBeNull();
    expect(resolvePress(entries, press("p"), first.pending, 900, false)).toEqual({ match: 1, pending: null });
  });

  it("drops the sequence after one second", () => {
    const { pending } = resolvePress(entries, press("g"), null, 0, false);
    expect(resolvePress(entries, press("c"), pending, 1001, false)).toEqual({ match: 3, pending: null });
  });

  it("treats an unrelated second key as a fresh one", () => {
    const { pending } = resolvePress(entries, press("g"), null, 0, false);
    expect(resolvePress(entries, press("/"), pending, 10, false)).toEqual({ match: 2, pending: null });
    expect(resolvePress(entries, press("x"), pending, 10, false)).toEqual({ match: null, pending: null });
  });

  it("lets the most recent registration win", () => {
    expect(resolvePress([...entries, parseCombo("/")], press("/"), null, 0, false).match).toBe(4);
  });
});

it("labels combos for each platform", () => {
  expect(comboLabel("mod+shift+k", false)).toBe("Ctrl+Shift+K");
  expect(comboLabel("mod+shift+k", true)).toBe("⌘⇧K");
  expect(comboLabel("g c", false)).toBe("G C");
  expect(comboLabel("Delete", false)).toBe("Delete");
  expect(comboLabel("?", false)).toBe("?");
});
