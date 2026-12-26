import { afterEach, describe, expect, it, vi } from "vitest";
import { fileRecents, pushRecent, readRecent, RECENT_CAP } from "./recents";

afterEach(() => vi.unstubAllGlobals());

function storage() {
  const held = new Map<string, string>();
  return {
    getItem: (key: string) => held.get(key) ?? null,
    setItem: (key: string, value: string) => void held.set(key, value),
  };
}

describe("recents", () => {
  it("keeps the newest first, without repeats, capped and per repository", () => {
    vi.stubGlobal("window", { localStorage: storage() });
    for (let i = 0; i < RECENT_CAP + 3; i += 1) pushRecent(fileRecents("wing"), `f${i}`);
    pushRecent(fileRecents("wing"), "f5");
    expect(readRecent(fileRecents("wing")).slice(0, 2)).toEqual(["f5", `f${RECENT_CAP + 2}`]);
    expect(readRecent(fileRecents("wing"))).toHaveLength(RECENT_CAP);
    expect(readRecent(fileRecents("rig"))).toEqual([]);
  });

  it("tolerates missing or damaged storage", () => {
    vi.stubGlobal("window", {});
    expect(() => pushRecent("projects", "wing")).not.toThrow();
    expect(readRecent("projects")).toEqual([]);
    vi.stubGlobal("window", { localStorage: { getItem: () => "{oops", setItem: () => undefined } });
    expect(readRecent("projects")).toEqual([]);
  });
});
