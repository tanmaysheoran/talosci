import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { offsetHeaders, setSharesOffset, setTimeView, sharesOffset, timeView } from "./timePreferences";

let stored: Record<string, string>;
beforeEach(() => {
  setTimeView("local");
  setSharesOffset(true);
  stored = {};
  vi.stubGlobal("window", { localStorage: {
    getItem: (key: string) => stored[key] ?? null,
    setItem: (key: string, value: string) => { stored[key] = value; },
  } });
});
afterEach(() => vi.unstubAllGlobals());

describe("time preferences", () => {
  it("starts in local time and ignores an unknown saved view", () => {
    expect(timeView()).toBe("local");
    setTimeView("author");
    expect(timeView()).toBe("author");
    stored["talosci-time-view"] = "mars";
    expect(timeView()).toBe("local");
  });

  it("sends the offset with writes until the author switches it off", () => {
    const expected = { "X-Talos-UTC-Offset": String(-new Date().getTimezoneOffset() || 0) };
    expect(offsetHeaders()).toEqual(expected);
    setSharesOffset(false);
    expect(offsetHeaders()).toEqual({});
    expect(stored["talosci-share-offset"]).toBe("false");
    setSharesOffset(true);
    expect(offsetHeaders()).toEqual(expected);
  });

  it("keeps working when storage is blocked", () => {
    vi.stubGlobal("window", { get localStorage() { throw new Error("blocked"); } });
    expect(() => setTimeView("utc")).not.toThrow();
    expect(timeView()).toBe("utc");
    setSharesOffset(false);
    expect(sharesOffset()).toBe(false);
    expect(offsetHeaders()).toEqual({});
  });
});
