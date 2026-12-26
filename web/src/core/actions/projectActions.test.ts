import { describe, expect, it, vi } from "vitest";
import type { Project } from "../api";
import { isMenuAction, type MenuAction, type MenuItem } from "../menuModel";
import { cloneCommand, DELETE_UNAVAILABLE, projectActions, type ProjectActionContext } from "./projectActions";

const project: Project = {
  id: "wing rig",
  name: "Wing rig",
  path: "/work/wing rig",
  delete_token: "token",
  role: "admin",
  branch_count: 2,
  latest_snapshot: {
    id: "a".repeat(64), message: "m", author: "a", actor_type: "human", timestamp: "2026-01-01T00:00:00Z",
    gate_summary: { passed: 1, warned: 0, failed: 0 },
  },
};

const context = (over: Partial<ProjectActionContext> = {}): ProjectActionContext => ({
  mode: "local",
  staticDemo: false,
  userIsAdmin: false,
  origin: "https://talos.test",
  go: vi.fn(),
  newTab: vi.fn(),
  copy: vi.fn(async () => {}),
  copyTable: vi.fn(async () => {}),
  remove: vi.fn(),
  destroy: vi.fn(),
  ...over,
});

const shape = (items: MenuItem[]) => items.map((item) => (isMenuAction(item) ? item.id : "-"));
const find = (items: MenuItem[], id: string) => items.filter(isMenuAction).find((item) => item.id === id) as MenuAction;

describe("projectActions", () => {
  it("orders open, copy, inspect, change and destructive in local mode", () => {
    const items = projectActions([project], context());
    expect(shape(items)).toEqual([
      "open", "open-tab", "-", "copy-name", "copy-path", "-", "branches", "actions", "compare", "-",
      "settings", "-", "remove", "delete",
    ]);
    expect(find(items, "remove").danger).toBe(true);
    expect(find(items, "delete").disabled).toBe(false);
  });

  it("offers the clone command and no folder actions on a server", () => {
    const run = context({ mode: "server" });
    const items = projectActions([{ ...project, role: "write" }], run);
    expect(shape(items)).toEqual([
      "open", "open-tab", "-", "copy-name", "copy-clone", "-", "branches", "actions", "compare",
    ]);
    void find(items, "copy-clone").onSelect();
    expect(run.copy).toHaveBeenCalledWith(cloneCommand("https://talos.test", "wing rig"), "clone command");
    expect(cloneCommand("https://talos.test", "wing rig"))
      .toBe("talos login https://talos.test\ntalos clone https://talos.test/wing%20rig");
  });

  it("shows settings to admins only", () => {
    expect(shape(projectActions([project], context({ mode: "server" })))).toContain("settings");
    expect(shape(projectActions([{ ...project, role: "read" }], context({ mode: "server", userIsAdmin: true }))))
      .toContain("settings");
    expect(shape(projectActions([{ ...project, role: "read" }], context({ mode: "server" }))))
      .not.toContain("settings");
  });

  it("explains a disabled deletion and a broken project", () => {
    const items = projectActions([{ ...project, delete_token: undefined, error: "Folder not found" }], context());
    expect(find(items, "delete").disabled).toBe(DELETE_UNAVAILABLE);
    expect(find(items, "remove").disabled).toBeFalsy();
    expect(find(items, "branches").disabled).toBe("Folder not found");
  });

  it("drops compare without two branches", () => {
    expect(shape(projectActions([{ ...project, branch_count: 1 }], context()))).not.toContain("compare");
  });

  it("is read only in the static demo", () => {
    expect(shape(projectActions([project], context({ mode: "demo", staticDemo: true })))).toEqual([
      "open", "open-tab", "-", "copy-name", "-", "branches", "actions", "compare",
    ]);
  });

  it("switches to plural copy actions with no bulk delete", () => {
    const run = context();
    const items = projectActions([project, { ...project, id: "b", name: "B" }], run);
    expect(shape(items)).toEqual(["copy-names", "copy-table"]);
    expect(find(items, "copy-names").label).toBe("Copy 2 names");
    void find(items, "copy-names").onSelect();
    expect(run.copy).toHaveBeenCalledWith("Wing rig\nB", "2 names");
  });
});
