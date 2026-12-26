import { useMemo, useState, type ReactNode } from "react";
import { blobPath, commitsPath, comparePath, treePath } from "../../app/paths";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { useFormDialog } from "../../components/ui/FormDialog";
import type { OpenMenu } from "../../components/ui/Menu";
import { useNotice } from "../../components/ui/Notice";
import {
  changeBlocked,
  fileMenu,
  filesOf,
  type FileAccess,
  type FileCommands,
  type FileLockInfo,
  type FileMenuContext,
} from "../../core/actions/fileActions";
import {
  checkFolderFree,
  commitScope,
  checkMoves,
  cleanPath,
  copyChanges,
  copyName,
  countLabel,
  deleteChanges,
  deleteMessage,
  destination,
  moveChanges,
  moveMessage,
  movesInto,
  plural,
  renameMessage,
  renameMoves,
  type FileChange,
  type FileTarget,
} from "../../core/actions/fileChanges";
import { HttpError, type Tree } from "../../core/api";
import { useCopy } from "../../core/copy";
import { isMenuAction } from "../../core/menuModel";
import { baseName, extensionOf, foldersOf, nearestFolder, parentFolder, type TreeEntry } from "../../core/tree";
import { useLinks } from "../lists/useLinks";
import { CommitDialog, type CommitRequest } from "./CommitDialog";
import { resolveTargets, targetsTable } from "./listing";

const DOWNLOAD_GAP_MS = 250;

export interface FileActionOptions {
  rev: string;
  branch: string | undefined;
  access: FileAccess;
  tree: Tree | null;
  folder: string;
  open?: (target: FileTarget) => void;
  uploadTo?: (folder: string) => void;
  newFileIn?: (folder: string) => void;
  onCommitted: (result: { to?: string; folder: string }) => void;
}

export interface FileActions {
  locks: ReadonlyMap<string, FileLockInfo>;
  menu: (paths: readonly string[]) => OpenMenu;
  run: (paths: readonly string[], ids: readonly string[]) => void;
  move: (paths: readonly string[], folder: string) => void;
  dialog: ReactNode;
}

export function useFileActions(options: FileActionOptions): FileActions {
  const { rev, branch, access, tree, folder } = options;
  const { client, session, mode } = useSession();
  const { repo, status, branches, snapshots, defaultBranch, isRepoAdmin, refresh } = useRepo();
  const [pending, setPending] = useState<{ id: number; request: CommitRequest } | null>(null);
  const links = useLinks();
  const copy = useCopy();
  const notify = useNotice();
  const ask = useFormDialog();
  const entries: readonly TreeEntry[] = tree?.entries ?? [];

  const locks = useMemo(
    () => new Map((status?.status.locks ?? []).map((lock) => [lock.path, lock])),
    [status],
  );
  const context: FileMenuContext = {
    access,
    locks,
    username: session?.user.username ?? "",
    isAdmin: isRepoAdmin,
  };

  const commit = async (changes: FileChange[], message: string, done: string) => {
    try {
      const { snapshot_id: snapshot } = await client.mutate!<{ snapshot_id: string }>(repo, "commits", {
        branch,
        parent: tree!.rev,
        message,
        changes,
      });
      const gone = new Set(changes.filter(({ source }) => source === undefined).map(({ path }) => path));
      const left = [...entries, ...changes.filter(({ source }) => source !== undefined)]
        .map(({ path }) => path)
        .filter((path) => !gone.has(path));
      const remaining = nearestFolder(left, folder);
      refresh();
      notify(`${done} Snapshot ${snapshot.slice(0, 8)}.`, {
        action: { label: "Open snapshot", onSelect: () => links.go(treePath(repo, snapshot, remaining)) },
      });
      return remaining;
    } catch (error) {
      if (error instanceof HttpError && error.status === 409) refresh();
      throw error;
    }
  };

  const openDialog = (request: Omit<CommitRequest, "description">) =>
    setPending((previous) => ({
      id: (previous?.id ?? 0) + 1,
      request: { ...request, description: commitScope(branch, mode === "local" && status?.status.branch === branch) },
    }));

  const rename = (target: FileTarget) => {
    const { path, kind } = target;
    const start = path.length - baseName(path).length;
    const end = kind === "file" ? path.length - extensionOf(path).length : path.length;
    openDialog({
      title: "Rename or move",
      field: { label: "Path", initial: path, selection: [start, end] },
      message: (value) => {
        try {
          const to = destination(target, value);
          return to === path ? `Rename ${path}` : renameMessage(path, to);
        } catch {
          return `Rename ${path}`;
        }
      },
      submitLabel: "Rename",
      submit: async (value, message) => {
        const to = destination(target, value);
        if (to !== path) checkFolderFree(to, entries);
        const changes = moveChanges(checkMoves(renameMoves(target, to), entries));
        const verb = parentFolder(path) === parentFolder(to) ? "Renamed" : "Moved";
        options.onCommitted({ to, folder: await commit(changes, message, `${verb} to ${to}.`) });
      },
    });
  };

  const move = (targets: FileTarget[], into = folder) => {
    const clean = (value: string) => (value.trim().replace(/^\/+/, "") ? cleanPath(value) : "");
    openDialog({
      title: `Move ${targets.length === 1 ? targets[0].path : countLabel(targets)}`,
      field: { label: "Folder", initial: into, placeholder: "Top folder", folders: foldersOf(entries) },
      message: (value) => moveMessage(targets, value.trim().replace(/^\/+|\/+$/g, "")),
      submitLabel: "Move",
      submit: async (value, message) => {
        const to = clean(value);
        const changes = moveChanges(checkMoves(movesInto(targets, to), entries));
        const done = `Moved ${countLabel(targets)} to ${to || "the top folder"}.`;
        options.onCommitted({ folder: await commit(changes, message, done) });
      },
    });
  };

  const duplicate = (target: FileTarget) => {
    const initial = copyName(target.path, entries);
    const start = initial.length - baseName(initial).length;
    openDialog({
      title: "Duplicate",
      field: { label: "New path", initial, selection: [start, initial.length - extensionOf(initial).length] },
      message: (value) => `Copy ${target.path} to ${value.trim()}`,
      submitLabel: "Duplicate",
      submit: async (value, message) => {
        const to = destination(target, value);
        checkFolderFree(to, entries);
        await commit(copyChanges(checkMoves([{ from: target.path, to }], entries)), message, `Copied to ${to}.`);
      },
    });
  };

  const remove = (targets: FileTarget[]) => {
    const paths = filesOf(targets).map(({ path }) => path);
    openDialog({
      title: `Delete ${plural(paths.length, "file")}`,
      paths,
      message: () => deleteMessage(targets),
      submitLabel: "Delete",
      danger: true,
      submit: async (_value, message) => {
        options.onCommitted({
          folder: await commit(deleteChanges(paths), message, `Deleted ${plural(paths.length, "file")}.`),
        });
      },
    });
  };

  const setLocks = async (paths: string[], locked: boolean) => {
    let changed = 0;
    try {
      for (const path of paths) {
        if (locked) await client.mutate!(repo, "locks", { path });
        else await client.mutate!(repo, `locks?path=${encodeURIComponent(path)}`, undefined, "DELETE");
        changed += 1;
      }
    } finally {
      if (changed > 0) refresh();
    }
    const verb = locked ? "Locked" : "Unlocked";
    notify(`${verb} ${paths.length === 1 ? paths[0] : plural(paths.length, "file")}.`);
  };

  const compare = (file: TreeEntry) => {
    if (extensionOf(file.path) !== ".stl") return undefined;
    const revisions = [
      ...branches.map(({ name }) => ({ value: name, label: name })),
      ...(snapshots?.snapshots ?? []).map(({ id, message }) => ({
        value: id,
        label: `${id.slice(0, 8)} ${message.slice(0, 50)}`,
      })),
    ].filter(({ value }) => value !== rev && value !== tree?.rev);
    if (revisions.length === 0) return undefined;
    return () => ask({
      title: "Compare with",
      description: `${file.path} at ${rev.length === 64 ? rev.slice(0, 8) : rev}`,
      fields: [{
        name: "base",
        label: "Branch or snapshot",
        options: revisions,
        initial: revisions.some(({ value }) => value === defaultBranch) ? defaultBranch : undefined,
      }],
      submitLabel: "Compare",
      onSubmit: async ({ base }) => {
        links.go(`${comparePath(repo, base, rev, "models")}&mesh=${encodeURIComponent(file.path)}`);
      },
    });
  };

  const download = async (files: TreeEntry[]) => {
    for (const [index, { path }] of files.entries()) {
      if (index > 0) await new Promise((resolve) => setTimeout(resolve, DOWNLOAD_GAP_MS));
      const anchor = document.createElement("a");
      anchor.href = client.fileUrl!(repo, tree?.rev ?? rev, path);
      anchor.download = baseName(path);
      document.body.append(anchor);
      anchor.click();
      anchor.remove();
    }
    if (files.length > 1) notify(`Started ${files.length} downloads.`);
  };

  const copyHash = async ({ path }: TreeEntry) => {
    const report = await client.formatReport!(repo, tree?.rev ?? rev, path, new AbortController().signal);
    if (!report.content_hash) throw new Error(`No content hash is recorded for ${path}.`);
    await copy(report.content_hash, "content hash");
  };

  const pageOf = ({ kind, path }: FileTarget, at: string) =>
    kind === "file" ? blobPath(repo, at, path) : treePath(repo, at, path);
  const pinned = tree?.rev;

  const commands: FileCommands = {
    open: options.open,
    openTab: (target) => links.newTab(pageOf(target, rev)),
    copyPaths: (paths) => copy(paths.join("\n"), paths.length === 1 ? "path" : `${paths.length} paths`),
    copyLink: (target) => copy(links.href(pageOf(target, rev)), "link"),
    copySnapshotLink: pinned && pinned !== rev
      ? (target) => copy(links.href(pageOf(target, pinned)), "snapshot link")
      : undefined,
    copyHash: client.formatReport ? copyHash : undefined,
    copyTable: (targets) => copy(targetsTable(targets, locks), `${targets.length} rows`),
    history: ({ path }) => links.go(`${commitsPath(repo, rev)}?path=${encodeURIComponent(path)}`),
    compare,
    download: client.fileUrl ? download : undefined,
    lock: (paths) => setLocks(paths, true),
    unlock: (paths) => setLocks(paths, false),
    rename,
    duplicate,
    move: (targets) => move(targets),
    remove,
    uploadTo: options.uploadTo,
    newFileIn: options.newFileIn,
  };

  const menu = (paths: readonly string[]): OpenMenu => {
    const found = resolveTargets(paths, entries);
    const targets = found.length > 0 || options.open ? found : paths.map((path) => ({ kind: "file" as const, path, files: [] }));
    return {
      label: targets.length === 1 ? targets[0].path : countLabel(targets),
      items: fileMenu(targets, context, commands),
    };
  };

  return {
    locks,
    menu,
    run: (paths, ids) => {
      const action = menu(paths).items.filter(isMenuAction).find(({ id }) => ids.includes(id));
      if (!action) return;
      if (action.disabled) return notify(action.disabled, { tone: "error" });
      void action.onSelect();
    },
    move: (paths, into) => {
      const targets = resolveTargets(paths, entries).filter(({ path }) => parentFolder(path) !== into);
      if (targets.length === 0) return;
      const reason = access.state === "write" && changeBlocked(targets, "move", context);
      if (reason) return notify(reason, { tone: "error" });
      move(targets, into);
    },
    dialog: pending && (
      <CommitDialog key={pending.id} request={pending.request} onClose={() => setPending(null)} />
    ),
  };
}
