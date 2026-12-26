import { describe, expect, it } from "vitest";
import {
  initialSelection,
  selectedInOrder,
  selectionReducer,
  type ListSelectionEvent,
  type ListSelectionState,
} from "./listSelection";

const ids = ["a", "b", "c", "d", "e"];

function play(...events: ListSelectionEvent[]): ListSelectionState {
  return events.reduce(selectionReducer, initialSelection(ids));
}
const after = (...events: ListSelectionEvent[]) => selectedInOrder(play(...events)).join("");
const click = (id: string): ListSelectionEvent => ({ type: "click", id });
const ctrlClick = (id: string): ListSelectionEvent => ({ type: "click", id, toggle: true });
const shiftClick = (id: string): ListSelectionEvent => ({ type: "click", id, extend: true });

describe("pointer selection", () => {
  it("replaces on click and toggles on ctrl-click", () => {
    expect(after(click("b"))).toBe("b");
    expect(after(click("b"), click("d"))).toBe("d");
    expect(after(click("b"), ctrlClick("d"))).toBe("bd");
    expect(after(click("b"), ctrlClick("d"), ctrlClick("b"))).toBe("d");
  });

  it("extends from the anchor in both directions", () => {
    expect(after(click("b"), shiftClick("d"))).toBe("bcd");
    expect(after(click("d"), shiftClick("b"))).toBe("bcd");
    expect(after(click("c"), shiftClick("e"), shiftClick("a"))).toBe("abc");
  });

  it("moves the anchor on ctrl-click and adds a range with ctrl and shift", () => {
    expect(after(click("a"), ctrlClick("c"), shiftClick("d"))).toBe("cd");
    expect(after(click("a"), ctrlClick("d"), { type: "click", id: "e", toggle: true, extend: true })).toBe("ade");
  });

  it("extends from the focused row when nothing was selected yet", () => {
    expect(after(shiftClick("c"))).toBe("c");
    expect(after({ type: "focus", id: "b" }, shiftClick("d"))).toBe("bcd");
  });
});

describe("keyboard selection", () => {
  const move = (to: "previous" | "next" | "first" | "last", from: string, extra = {}): ListSelectionEvent =>
    ({ type: "move", to, from, ...extra });

  it("moves the selection and stops at the ends", () => {
    expect(after(click("a"), move("next", "a"))).toBe("b");
    expect(after(click("a"), move("previous", "a"))).toBe("a");
    expect(after(click("e"), move("next", "e"))).toBe("e");
    expect(after(click("c"), move("last", "c"))).toBe("e");
    expect(after(click("c"), move("first", "c"))).toBe("a");
  });

  it("grows and shrinks around the anchor with shift", () => {
    const extend = { extend: true };
    expect(after(click("b"), move("next", "b", extend), move("next", "c", extend))).toBe("bcd");
    expect(after(click("b"), move("next", "b", extend), move("previous", "c", extend))).toBe("b");
    expect(after(click("b"), move("previous", "b", extend))).toBe("ab");
    expect(after(click("c"), move("last", "c", extend))).toBe("cde");
    expect(after({ type: "focus", id: "b" }, move("next", "b", extend))).toBe("bc");
  });

  it("moves without selecting so separate rows can be toggled", () => {
    const state = play(click("a"), move("next", "a", { keep: true }), move("next", "b", { keep: true }), { type: "toggle", id: "c" });
    expect(selectedInOrder(state)).toEqual(["a", "c"]);
    expect(state.active).toBe("c");
  });

  it("selects all and clears without losing its place", () => {
    expect(after(click("c"), { type: "all" })).toBe("abcde");
    const cleared = play(click("c"), { type: "all" }, { type: "clear" });
    expect(cleared.selected.size).toBe(0);
    expect(cleared.active).toBe("c");
  });
});

describe("menu target", () => {
  it("keeps a selection that contains the row and replaces one that does not", () => {
    expect(after(click("d"), ctrlClick("b"), { type: "menu", id: "d" })).toBe("bd");
    expect(after(click("d"), ctrlClick("b"), { type: "menu", id: "a" })).toBe("a");
  });
});

describe("refresh", () => {
  const order = (next: string[]): ListSelectionEvent => ({ type: "order", ids: next });

  it("drops ids that disappeared and moves to the nearest row that is left", () => {
    const state = play(click("b"), shiftClick("d"), order(["a", "b", "e"]));
    expect(selectedInOrder(state)).toEqual(["b"]);
    expect(state.active).toBe("e");
    expect(play(click("e"), order(["a", "b"])).active).toBe("b");
  });

  it("forgets a lost anchor instead of extending from it", () => {
    expect(after(click("b"), order(["a", "c", "d", "e"]), shiftClick("d"))).toBe("cd");
  });

  it("follows a new sort order", () => {
    expect(after(click("a"), order(["e", "a", "c", "b", "d"]), shiftClick("b"))).toBe("acb");
  });

  it("returns the same state when nothing changed or the list is loading", () => {
    const state = play(click("b"));
    expect(selectionReducer(state, order([...ids]))).toBe(state);
    expect(selectionReducer(state, order([]))).toBe(state);
  });
});
