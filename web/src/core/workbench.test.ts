import { describe, expect, it } from "vitest";
import { Registry, type FileResource } from "./registry";
import { formatRoute, parseRoute, tabId } from "./router";

describe("workbench routes", () => {
  it("round-trips an active file tab, arbitrary paths and branch names", () => {
    const file = { type: "file", rev: "feat/flap-up", path: "params/wing + trim #2.yaml" };
    const route = { repo: "wing", base: "main", head: file.rev, tabs: [{ type: "replay" }, file], active: tabId(file) };
    expect(parseRoute(formatRoute(route))).toEqual(route);
  });

  it("ignores invalid tabs and coalesces duplicates", () => {
    const params = new URLSearchParams();
    params.append("tab", "corrupt");
    params.append("tab", '"diff"');
    params.append("tab", '"diff"');
    params.append("tab", '["file","rev",""]');
    expect(parseRoute(`#${params}`).tabs).toEqual([{ type: "diff" }]);
  });
});

describe("viewer registry", () => {
  it("returns all matching viewers in registration order and rejects duplicate IDs", () => {
    const registry = new Registry();
    const code = { id: "code", title: "Code", match: (resource: FileResource) => resource.file.kind === "yaml", component: () => null };
    registry.registerViewer(code);
    registry.registerViewer({ ...code, id: "semantic", title: "YAML diff" });
    const file = { type: "file" as const, path: "wing.yml", rev: "main", file: { kind: "yaml", data: new Blob(), rev: "main" } };
    expect(registry.matchViewers(file).map(({ id }) => id)).toEqual(["code", "semantic"]);
    expect(() => registry.registerViewer(code)).toThrow("Already registered");
  });
});
