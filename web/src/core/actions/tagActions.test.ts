import { describe, expect, it, vi } from "vitest";
import { isMenuAction, type MenuItem } from "../menuModel";
import { tagMenu, type Tag, type TagCommands, type TagPermissions } from "./tagActions";

const tag = (name: string, created_at: string): Tag => ({ name, target: `id-${name}`, annotation: { creator: "Asha", message: "m", created_at } });
const permissions: TagPermissions = { defaultBranch: "main", canOpenFiles: true, canCompare: true, canWrite: true, canDelete: true };
const commands = () => ({
  openFiles: vi.fn(), copy: vi.fn(async () => {}), compare: vi.fn(), compareWith: vi.fn(), newBranch: vi.fn(), createTag: vi.fn(), remove: vi.fn(),
}) satisfies TagCommands;
const shape = (items: MenuItem[]) => items.map((item) => (isMenuAction(item) ? item.label : "-"));

describe("tag menu", () => {
  it("puts delete last and only for administrators", () => {
    expect(shape(tagMenu([tag("v1", "1")], permissions, commands()))).toEqual([
      "Open files", "-", "Copy name", "Copy snapshot ID", "-", "Compare with main", "-", "New branch from here…", "-", "Delete…",
    ]);
    expect(shape(tagMenu([tag("v1", "1")], { ...permissions, canDelete: false }, commands()))).not.toContain("Delete…");
  });

  it("switches to plural actions with the earlier tag as base", () => {
    const spy = commands();
    const items = tagMenu([tag("v10", "2026-02"), tag("v2", "2026-01")], permissions, spy);
    expect(shape(items)).toEqual(["Copy 2 names", "Copy 2 snapshot IDs", "Copy as table", "-", "Compare selected"]);
    void items.filter(isMenuAction).at(-1)!.onSelect();
    expect(spy.compare).toHaveBeenCalledWith("v2", "v10");
  });
});
