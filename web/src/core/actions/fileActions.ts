import { menuGroups, type MenuAction, type MenuItem } from "../menuModel";
import { comboLabel } from "../shortcuts";
import { SYMLINK_MODE, type TreeEntry } from "../tree";
import { CHANGE_LIMIT, countLabel, plural, type FileTarget } from "./fileChanges";

export const DOWNLOAD_LIMIT = 20;

export type FileAccess =
  | { state: "write" }
  | { state: "blocked"; reason: string }
  | { state: "none" };

export interface FileLockInfo {
  owner: string;
  reason: string;
}

export interface FileMenuContext {
  access: FileAccess;
  locks: ReadonlyMap<string, FileLockInfo>;
  username: string;
  isAdmin: boolean;
}

type Act<T> = (target: T) => void | Promise<unknown>;

export interface FileCommands {
  open?: Act<FileTarget>;
  openTab: Act<FileTarget>;
  copyPaths: Act<string[]>;
  copyLink: Act<FileTarget>;
  copySnapshotLink?: Act<FileTarget>;
  copyHash?: Act<TreeEntry>;
  copyTable: Act<FileTarget[]>;
  history: Act<FileTarget>;
  compare?: (file: TreeEntry) => (() => void | Promise<unknown>) | undefined;
  download?: Act<TreeEntry[]>;
  lock: Act<string[]>;
  unlock: Act<string[]>;
  rename: Act<FileTarget>;
  duplicate: Act<FileTarget>;
  move: Act<FileTarget[]>;
  remove: Act<FileTarget[]>;
  uploadTo?: Act<string>;
  newFileIn?: Act<string>;
}

export interface FolderCommands {
  newFile: () => void;
  uploadFiles: () => void;
  uploadFolder: () => void;
  copyPath: () => void | Promise<unknown>;
  selectAll: () => void;
}

export function filesOf(targets: readonly FileTarget[]): TreeEntry[] {
  return [...new Map(targets.flatMap(({ files }) => files).map((file) => [file.path, file])).values()];
}

export function changeBlocked(
  targets: readonly FileTarget[],
  change: "move" | "copy" | "delete",
  { access, locks, username }: FileMenuContext,
): string | false {
  if (access.state === "blocked") return access.reason;
  const files = filesOf(targets);
  const single = targets.length === 1 && targets[0].kind === "file";
  const limit = change === "move" ? CHANGE_LIMIT / 2 : CHANGE_LIMIT;
  if (files.length > limit) {
    return `${plural(files.length, "file")}. One commit can ${change} at most ${limit}.`;
  }
  const link = files.find(({ mode }) => mode === SYMLINK_MODE);
  if (link) {
    return single ? "Symbolic links can't be changed here." : `${link.path} is a symbolic link and can't be changed here.`;
  }
  if (change === "copy") return false;
  const held = files.find(({ path }) => locks.has(path) && locks.get(path)!.owner !== username);
  if (!held) return false;
  const { owner } = locks.get(held.path)!;
  return single ? `Locked by ${owner}.` : `${held.path} is locked by ${owner}.`;
}

function lockActions(files: TreeEntry[], context: FileMenuContext, commands: FileCommands): (MenuAction | false)[] {
  if (context.access.state !== "write") return [];
  const { locks, username, isAdmin } = context;
  const paths = files.map(({ path }) => path);
  const free = paths.filter((path) => !locks.has(path));
  const held = paths.filter((path) => locks.has(path));
  const mine = held.filter((path) => isAdmin || locks.get(path)!.owner === username);
  const label = (verb: string, count: number) =>
    paths.length === 1 ? verb : `${verb} ${plural(count, "file")}`;
  const tooMany = (count: number, verb: string) =>
    count > CHANGE_LIMIT && `${verb} at most ${CHANGE_LIMIT} files at a time.`;
  return [
    free.length > 0 && {
      id: "lock",
      label: label("Lock", free.length),
      disabled: tooMany(free.length, "Lock"),
      onSelect: () => commands.lock(free),
    },
    held.length > 0 && {
      id: "unlock",
      label: label("Unlock", mine.length || held.length),
      disabled: mine.length === 0 ? `Locked by ${locks.get(held[0])!.owner}.` : tooMany(mine.length, "Unlock"),
      onSelect: () => commands.unlock(mine),
    },
  ];
}

export function fileMenu(
  targets: readonly FileTarget[],
  context: FileMenuContext,
  commands: FileCommands,
): MenuItem[] {
  const [target] = targets;
  if (!target) return [];
  if (targets.length > 1) return severalMenu([...targets], context, commands);

  const { path, kind } = target;
  const { open, copySnapshotLink, copyHash, download, uploadTo, newFileIn } = commands;
  const mayChange = context.access.state !== "none" && target.files.length > 0;
  const writes = context.access.state === "write";
  const isFile = kind === "file";
  const [file] = target.files;
  const compare = isFile && file && commands.compare?.(file);
  const change: (MenuAction | false)[] = [
    mayChange && {
      id: "rename",
      label: "Rename or move…",
      hint: "F2",
      disabled: changeBlocked(targets, "move", context),
      onSelect: () => commands.rename(target),
    },
    isFile && writes && {
      id: "duplicate",
      label: "Duplicate…",
      disabled: changeBlocked(targets, "copy", context),
      onSelect: () => commands.duplicate(target),
    },
  ];
  return menuGroups(
    [
      open && { id: "open", label: "Open", hint: "Enter", onSelect: () => open(target) },
      isFile && { id: "open-tab", label: "Open in new tab", onSelect: () => commands.openTab(target) },
    ],
    [
      { id: "copy-path", label: "Copy path", hint: open && comboLabel("mod+c"), onSelect: () => commands.copyPaths([path]) },
      { id: "copy-link", label: "Copy link", onSelect: () => commands.copyLink(target) },
      isFile && copySnapshotLink && {
        id: "copy-snapshot-link",
        label: "Copy snapshot link",
        onSelect: () => copySnapshotLink(target),
      },
      isFile && file && copyHash && { id: "copy-hash", label: "Copy content hash", onSelect: () => copyHash(file) },
    ],
    [
      isFile && { id: "history", label: "History", onSelect: () => commands.history(target) },
      compare && { id: "compare", label: "Compare with…", onSelect: compare },
    ],
    [isFile && file && download && { id: "download", label: "Download", onSelect: () => download([file]) }],
    isFile ? [...lockActions([...target.files], context, commands), ...change] : [
      writes && uploadTo && { id: "upload", label: "Upload here…", onSelect: () => uploadTo(path) },
      writes && newFileIn && { id: "new-file", label: "New file here…", onSelect: () => newFileIn(path) },
      ...change,
    ],
    [mayChange && deleteAction(targets, "Delete…", context, commands)],
  );
}

function deleteAction(
  targets: readonly FileTarget[],
  label: string,
  context: FileMenuContext,
  commands: FileCommands,
): MenuAction {
  return {
    id: "delete",
    label,
    hint: "Del",
    danger: true,
    disabled: changeBlocked(targets, "delete", context),
    onSelect: () => commands.remove([...targets]),
  };
}

function severalMenu(targets: FileTarget[], context: FileMenuContext, commands: FileCommands): MenuItem[] {
  const files = filesOf(targets);
  const { download } = commands;
  const mayChange = context.access.state !== "none";
  return menuGroups(
    [
      {
        id: "copy-path",
        label: `Copy ${targets.length} paths`,
        hint: comboLabel("mod+c"),
        onSelect: () => commands.copyPaths(targets.map(({ path }) => path)),
      },
      { id: "copy-table", label: "Copy as table", onSelect: () => commands.copyTable(targets) },
    ],
    [download && {
      id: "download",
      label: `Download ${plural(files.length, "file")}`,
      disabled: files.length > DOWNLOAD_LIMIT && `Download at most ${DOWNLOAD_LIMIT} files at a time.`,
      onSelect: () => download(files),
    }],
    [
      ...lockActions(files, context, commands),
      mayChange && {
        id: "move",
        label: `Move ${countLabel(targets)} to folder…`,
        hint: "F2",
        disabled: changeBlocked(targets, "move", context),
        onSelect: () => commands.move(targets),
      },
    ],
    [mayChange && deleteAction(targets, `Delete ${countLabel(targets)}…`, context, commands)],
  );
}

export function folderMenu(
  folder: string,
  rowCount: number,
  access: FileAccess,
  commands: FolderCommands,
): MenuItem[] {
  const writes = access.state === "write";
  return menuGroups(
    [
      writes && { id: "new-file", label: "New file…", onSelect: commands.newFile },
      writes && { id: "upload-files", label: "Upload files…", onSelect: commands.uploadFiles },
      writes && { id: "upload-folder", label: "Upload folder…", onSelect: commands.uploadFolder },
    ],
    [
      folder !== "" && { id: "copy-folder-path", label: "Copy folder path", onSelect: commands.copyPath },
      rowCount > 0 && { id: "select-all", label: "Select all", hint: comboLabel("mod+a"), onSelect: commands.selectAll },
    ],
  );
}
