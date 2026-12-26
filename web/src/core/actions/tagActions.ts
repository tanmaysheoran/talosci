import { menuGroups, type MenuItem } from "../menuModel";
import { toTsv } from "../copy";
import type { RefCommands, RefPermissions } from "./commitActions";

export interface Tag {
  name: string;
  target: string;
  annotation: { creator: string; message: string; created_at: string } | null;
}

export interface TagPermissions extends RefPermissions {
  canDelete: boolean;
}

export interface TagCommands extends RefCommands {
  remove: (name: string) => void | Promise<unknown>;
}

export function tagTsv(tags: readonly Tag[]): string {
  return toTsv(
    ["Name", "Snapshot", "Annotation", "Creator", "Created"],
    tags.map(({ name, target, annotation }) => [
      name, target, annotation?.message ?? "", annotation?.creator ?? "", annotation?.created_at ?? "",
    ]),
  );
}

export function tagMenu(tags: readonly Tag[], permissions: TagPermissions, commands: TagCommands): MenuItem[] {
  const { defaultBranch, canOpenFiles, canCompare, canWrite, canDelete } = permissions;
  if (tags.length > 1) {
    const count = tags.length;
    const [older, newer] = [...tags].sort((a, b) =>
      (a.annotation?.created_at ?? "").localeCompare(b.annotation?.created_at ?? ""));
    return menuGroups(
      [
        { id: "copy-names", label: `Copy ${count} names`, onSelect: () => commands.copy(tags.map(({ name }) => name).join("\n"), `${count} names`) },
        { id: "copy-ids", label: `Copy ${count} snapshot IDs`, onSelect: () => commands.copy(tags.map(({ target }) => target).join("\n"), `${count} snapshot IDs`) },
        { id: "copy-table", label: "Copy as table", onSelect: () => commands.copy(tagTsv(tags), "table") },
      ],
      [canCompare && count === 2 && { id: "compare-selected", label: "Compare selected", onSelect: () => commands.compare(older.name, newer.name) }],
    );
  }
  const tag = tags[0];
  if (!tag) return [];
  return menuGroups(
    [canOpenFiles && { id: "open", label: "Open files", hint: "Enter", onSelect: () => commands.openFiles(tag.name) }],
    [
      { id: "copy-name", label: "Copy name", onSelect: () => commands.copy(tag.name, "name") },
      { id: "copy-id", label: "Copy snapshot ID", onSelect: () => commands.copy(tag.target, "snapshot ID") },
    ],
    [canCompare && { id: "compare-default", label: `Compare with ${defaultBranch}`, onSelect: () => commands.compare(defaultBranch, tag.name) }],
    [canWrite && { id: "new-branch", label: "New branch from here…", onSelect: () => commands.newBranch(tag.name) }],
    [canDelete && { id: "delete", label: "Delete…", danger: true, onSelect: () => commands.remove(tag.name) }],
  );
}
