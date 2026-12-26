import { menuGroups, type MenuItem } from "../menuModel";

export interface FileLock {
  path: string;
  owner: string;
  branch: string;
  reason: string;
}

export interface LockPermissions {
  canOpenFiles: boolean;
  canWrite: boolean;
  isAdmin: boolean;
  username: string;
}

export interface LockCommands {
  openFile: (lock: FileLock) => void;
  copy: (text: string, what: string) => Promise<void>;
  unlock: (locks: FileLock[]) => void | Promise<unknown>;
}

export function canUnlock(lock: FileLock, { canWrite, isAdmin, username }: LockPermissions): boolean {
  return canWrite && (isAdmin || lock.owner === username);
}

export function lockMenu(locks: readonly FileLock[], permissions: LockPermissions, commands: LockCommands): MenuItem[] {
  const count = locks.length;
  if (count === 0) return [];
  const one = count === 1 ? locks[0] : null;
  const releasable = locks.every((lock) => canUnlock(lock, permissions));
  return menuGroups(
    [one && permissions.canOpenFiles && { id: "open", label: "Open file", hint: "Enter", onSelect: () => commands.openFile(one) }],
    [{
      id: "copy-path",
      label: one ? "Copy path" : `Copy ${count} paths`,
      onSelect: () => commands.copy(locks.map(({ path }) => path).join("\n"), one ? "path" : `${count} paths`),
    }],
    [releasable && { id: "unlock", label: one ? "Unlock" : `Unlock ${count} files`, onSelect: () => commands.unlock([...locks]) }],
  );
}
