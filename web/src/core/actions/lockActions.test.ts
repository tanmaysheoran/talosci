import { describe, expect, it, vi } from "vitest";
import { isMenuAction, type MenuItem } from "../menuModel";
import { lockMenu, type FileLock, type LockPermissions } from "./lockActions";

const lock = (path: string, owner: string): FileLock => ({ path, owner, branch: "main", reason: "" });
const writer: LockPermissions = { canOpenFiles: true, canWrite: true, isAdmin: false, username: "asha" };
const commands = () => ({ openFile: vi.fn(), copy: vi.fn(async () => {}), unlock: vi.fn() });
const shape = (items: MenuItem[]) => items.map((item) => (isMenuAction(item) ? item.label : "-"));

describe("lock menu", () => {
  it("offers unlock only for your own lock unless you administer", () => {
    expect(shape(lockMenu([lock("a.step", "asha")], writer, commands()))).toEqual(["Open file", "-", "Copy path", "-", "Unlock"]);
    expect(shape(lockMenu([lock("a.step", "ravi")], writer, commands()))).not.toContain("Unlock");
    expect(shape(lockMenu([lock("a.step", "ravi")], { ...writer, isAdmin: true }, commands()))).toContain("Unlock");
    expect(shape(lockMenu([lock("a.step", "asha")], { ...writer, canWrite: false }, commands()))).not.toContain("Unlock");
  });

  it("acts on a selection only when every lock can be released", () => {
    const spy = commands();
    const mine = [lock("a.step", "asha"), lock("b.step", "asha")];
    const items = lockMenu(mine, writer, spy);
    expect(shape(items)).toEqual(["Copy 2 paths", "-", "Unlock 2 files"]);
    void items.filter(isMenuAction).at(-1)!.onSelect();
    expect(spy.unlock).toHaveBeenCalledWith(mine);
    expect(shape(lockMenu([mine[0], lock("c.step", "ravi")], writer, commands()))).toEqual(["Copy 2 paths"]);
  });
});
