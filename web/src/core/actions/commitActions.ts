import { menuGroups, type MenuItem } from "../menuModel";
import { toTsv } from "../copy";
import type { SnapshotLogEntry } from "../../types";

export interface RefCommands {
  openFiles: (rev: string) => void;
  copy: (text: string, what: string) => Promise<void>;
  compare: (base: string, head: string) => void;
  compareWith: (ref: string) => void | Promise<unknown>;
  newBranch: (start: string) => void | Promise<unknown>;
  createTag: (revision: string) => void | Promise<unknown>;
}

export interface RefPermissions {
  defaultBranch: string;
  canOpenFiles: boolean;
  canCompare: boolean;
  canWrite: boolean;
}

export interface CommitCommands extends RefCommands {
  openChanges: (parent: string, id: string) => void;
  commitUrl: (id: string) => string;
  download?: (commit: SnapshotLogEntry) => (() => void) | undefined;
}

export function commitTsv(commits: readonly SnapshotLogEntry[]): string {
  return toTsv(
    ["ID", "Message", "Author", "Actor", "Timestamp", "Tags"],
    commits.map((commit) => [
      commit.id, commit.message, commit.author, commit.actor_type, commit.timestamp, commit.tags.join(", "),
    ]),
  );
}

export function commitMenu(
  commits: readonly SnapshotLogEntry[],
  permissions: RefPermissions,
  commands: CommitCommands,
): MenuItem[] {
  const { defaultBranch, canOpenFiles, canCompare, canWrite } = permissions;
  if (commits.length > 1) {
    const [newer, older] = commits;
    return menuGroups(
      [
        { id: "copy-ids", label: `Copy ${commits.length} IDs`, onSelect: () => commands.copy(commits.map(({ id }) => id).join("\n"), `${commits.length} IDs`) },
        { id: "copy-table", label: "Copy as table", onSelect: () => commands.copy(commitTsv(commits), "table") },
      ],
      [canCompare && commits.length === 2 && { id: "compare-selected", label: "Compare selected", onSelect: () => commands.compare(older.id, newer.id) }],
    );
  }
  const commit = commits[0];
  if (!commit) return [];
  const parent = commit.parents[0];
  const download = commands.download?.(commit);
  return menuGroups(
    [
      canOpenFiles && { id: "browse", label: "Browse files", hint: "Enter", onSelect: () => commands.openFiles(commit.id) },
      canCompare && Boolean(parent) && { id: "changes", label: "Open changes", onSelect: () => commands.openChanges(parent, commit.id) },
      download && { id: "download", label: "Download file", onSelect: download },
    ],
    [
      { id: "copy-id", label: "Copy ID", onSelect: () => commands.copy(commit.id, "ID") },
      { id: "copy-message", label: "Copy message", onSelect: () => commands.copy(commit.message, "message") },
      { id: "copy-link", label: "Copy link", onSelect: () => commands.copy(commands.commitUrl(commit.id), "link") },
    ],
    [
      canCompare && { id: "compare-default", label: `Compare with ${defaultBranch}`, onSelect: () => commands.compare(defaultBranch, commit.id) },
      canCompare && { id: "compare-with", label: "Compare with…", onSelect: () => commands.compareWith(commit.id) },
    ],
    [
      canWrite && { id: "new-branch", label: "New branch from here…", onSelect: () => commands.newBranch(commit.id) },
      canWrite && { id: "create-tag", label: "Create tag here…", onSelect: () => commands.createTag(commit.id) },
    ],
  );
}
