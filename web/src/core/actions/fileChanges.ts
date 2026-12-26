import { baseName, extensionOf, joinPath, parentFolder, trimSlashes, type TreeEntry } from "../tree";

export const CHANGE_LIMIT = 100;

export interface FileTarget {
  kind: "file" | "folder";
  path: string;
  files: readonly TreeEntry[];
}

export interface FileChange {
  path: string;
  text: null;
  source?: string;
}

export interface FileMove {
  from: string;
  to: string;
}

const RESERVED_SEGMENTS = new Set(["", ".", "..", ".talos"]);

export function cleanPath(input: string): string {
  const path = trimSlashes(input.trim());
  if (!path) throw new Error("Enter a path.");
  if (path.includes("\\") || path.split("/").some((segment) => RESERVED_SEGMENTS.has(segment))) {
    throw new Error(`${path} is not a valid path.`);
  }
  return path;
}

export function destination(target: Pick<FileTarget, "path">, input: string): string {
  const typed = input.trim();
  if (!typed.endsWith("/")) return cleanPath(typed);
  return joinPath(trimSlashes(typed) && cleanPath(typed), baseName(target.path));
}

export function renameMoves(target: FileTarget, to: string): FileMove[] {
  return target.files.map(({ path }) => ({ from: path, to: to + path.slice(target.path.length) }));
}

export function movesInto(targets: readonly FileTarget[], folder: string): FileMove[] {
  return targets.flatMap((target) => renameMoves(target, joinPath(folder, baseName(target.path))));
}

export function checkMoves(moves: readonly FileMove[], entries: readonly TreeEntry[]): FileMove[] {
  const existing = new Set(entries.map(({ path }) => path));
  const changed = moves.filter(({ from, to }) => from !== to);
  if (changed.length === 0) throw new Error("Choose a different path. Nothing would change.");
  const claimed = new Set<string>();
  for (const { to } of changed) {
    if (existing.has(to)) throw new Error(`${to} already exists.`);
    if (claimed.has(to)) throw new Error(`Two files would become ${to}.`);
    claimed.add(to);
  }
  return changed;
}

export function checkFolderFree(to: string, entries: readonly TreeEntry[]): void {
  if (entries.some(({ path }) => path.startsWith(`${to}/`))) {
    throw new Error(`${to} is already a folder. Type ${to}/ to move into it.`);
  }
}

export function copyChanges(moves: readonly FileMove[]): FileChange[] {
  return moves.map(({ from, to }) => ({ path: to, text: null, source: from }));
}

export function deleteChanges(paths: readonly string[]): FileChange[] {
  return paths.map((path) => ({ path, text: null }));
}

export function moveChanges(moves: readonly FileMove[]): FileChange[] {
  return [...copyChanges(moves), ...deleteChanges(moves.map(({ from }) => from))];
}

export function copyName(path: string, entries: readonly TreeEntry[]): string {
  const existing = new Set(entries.map((entry) => entry.path));
  const extension = path.slice(path.length - extensionOf(path).length);
  const stem = path.slice(0, path.length - extension.length);
  for (let number = 1; ; number += 1) {
    const candidate = `${stem}-copy${number === 1 ? "" : number}${extension}`;
    if (!existing.has(candidate)) return candidate;
  }
}

export function plural(count: number, noun: string): string {
  return `${count.toLocaleString("en")} ${noun}${count === 1 ? "" : "s"}`;
}

export function countLabel(targets: readonly FileTarget[]): string {
  return plural(targets.length, targets.every(({ kind }) => kind === "file") ? "file" : "item");
}

function subject(targets: readonly FileTarget[]): string {
  return targets.length === 1 ? targets[0].path : countLabel(targets);
}

export function renameMessage(from: string, to: string): string {
  return `${parentFolder(from) === parentFolder(to) ? "Rename" : "Move"} ${from} to ${to}`;
}

export function moveMessage(targets: readonly FileTarget[], folder: string): string {
  return `Move ${subject(targets)} to ${folder || "the top folder"}`;
}

export function deleteMessage(targets: readonly FileTarget[]): string {
  return `Delete ${subject(targets)}`;
}

export function commitScope(branch: string | undefined, hasFolder: boolean): string {
  return hasFolder
    ? `Commits to ${branch}. The files in your project folder stay as they are.`
    : `Commits to ${branch}.`;
}
