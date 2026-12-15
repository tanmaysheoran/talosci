import { describe, expect, it } from "vitest";
import { isLegacyHash, mapLegacyHash, parseRoute } from "./legacyUrl";

describe("legacyUrl", () => {
  it("detects legacy hashes and ignores HashRouter paths", () => {
    expect(isLegacyHash("#repo=wing&base=main&head=feat")).toBe(true);
    expect(isLegacyHash("#/wing/tree/main")).toBe(false);
    expect(isLegacyHash("")).toBe(false);
  });

  it("maps legacy review, replay, file, branches, audit, and account links", () => {
    expect(mapLegacyHash("#repo=wing&base=main&head=feat&active=review")).toBe(
      "/wing/compare/main...feat",
    );
    expect(mapLegacyHash("#repo=wing&base=main&head=feat&active=replay")).toBe(
      "/wing/compare/main...feat?view=replay",
    );
    const fileActive = encodeURIComponent(JSON.stringify(["file", "feat/a", "cad/wing.stl"]));
    expect(mapLegacyHash(`#repo=wing&active=${fileActive}`)).toBe(
      "/wing/blob/feat/a/cad/wing.stl",
    );
    expect(mapLegacyHash("#repo=wing&active=branches")).toBe("/wing/branches");
    expect(mapLegacyHash("#repo=wing&active=audit")).toBe("/wing/audit");
    expect(mapLegacyHash("#repo=wing&active=account")).toBe("/settings");
  });

  it("preserves malformed-tab tolerance in parseRoute", () => {
    const parsed = parseRoute("#repo=wing&tab=not-json&tab=%22review%22");
    expect(parsed.repo).toBe("wing");
    expect(parsed.tabs).toEqual([{ type: "review" }]);
  });
});
