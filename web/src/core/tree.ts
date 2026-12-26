import { naturalCompare } from "./sorting";

export const SYMLINK_MODE = "120000";

export interface TreeEntry {
  path: string;
  artifact_id: string;
  mode?: string;
  size_bytes?: number | null;
}

export interface FolderItem {
  kind: "folder";
  name: string;
  path: string;
  fileCount: number;
  size: number | null | undefined;
  isOpenFoamCase: boolean;
}

export interface FileItem {
  kind: "file";
  name: string;
  path: string;
  size: number | null | undefined;
  entry: TreeEntry;
}

export type ListingItem = FolderItem | FileItem;

export interface DirectoryListing {
  path: string;
  directories: FolderItem[];
  files: FileItem[];
  readmePath: string | null;
  isOpenFoamCase: boolean;
}

export function trimSlashes(path: string): string {
  return path.replace(/^\/+|\/+$/g, "");
}

export function baseName(path: string): string {
  return path.slice(path.lastIndexOf("/") + 1);
}

export function parentFolder(path: string): string {
  return path.slice(0, Math.max(0, path.lastIndexOf("/")));
}

export function joinPath(folder: string, name: string): string {
  return folder ? `${folder}/${name}` : name;
}

export function extensionOf(path: string): string {
  const match = /.(\.(?:tar\.[^.]+|(?:cas|msh|dat)\.(?:h5|gz)|[^.]+))$/i.exec(baseName(path));
  return match ? match[1].toLowerCase() : "";
}

export function detectOpenFoamCases(entries: readonly { path: string }[]): Set<string> {
  const cases = new Set<string>();
  for (const { path } of entries) {
    if (path === "system/controlDict") {
      cases.add("");
    } else if (path.endsWith("/system/controlDict")) {
      cases.add(path.slice(0, -"/system/controlDict".length));
    }
  }
  return cases;
}

function addSizes(total: number | null | undefined, next: number | null | undefined) {
  if (total === undefined || next === undefined) return undefined;
  return total === null || next === null ? null : total + next;
}

export function fileItem(entry: TreeEntry): FileItem {
  return { kind: "file", name: baseName(entry.path), path: entry.path, size: entry.size_bytes, entry };
}

export function listDirectory(entries: readonly TreeEntry[], rawDirPath = ""): DirectoryListing {
  const path = trimSlashes(rawDirPath);
  const prefix = path ? `${path}/` : "";
  const cases = detectOpenFoamCases(entries);
  const directories = new Map<string, FolderItem>();
  const files: FileItem[] = [];

  for (const entry of entries) {
    if (!entry.path.startsWith(prefix)) continue;
    const rest = entry.path.slice(prefix.length);
    const slash = rest.indexOf("/");
    if (slash < 0) {
      files.push(fileItem(entry));
      continue;
    }
    const name = rest.slice(0, slash);
    const folder = directories.get(name);
    if (folder) {
      folder.fileCount += 1;
      folder.size = addSizes(folder.size, entry.size_bytes);
    } else {
      directories.set(name, {
        kind: "folder",
        name,
        path: prefix + name,
        fileCount: 1,
        size: entry.size_bytes,
        isOpenFoamCase: cases.has(prefix + name),
      });
    }
  }

  return {
    path,
    directories: [...directories.values()].sort((a, b) => naturalCompare(a.name, b.name)),
    files: files.sort((a, b) => naturalCompare(a.name, b.name)),
    readmePath: files.find(({ name }) => name.toLowerCase() === "readme.md")?.path ?? null,
    isOpenFoamCase: cases.has(path),
  };
}

export function filesUnder(entries: readonly TreeEntry[], folder: string): TreeEntry[] {
  const prefix = folder ? `${folder}/` : "";
  return entries.filter(({ path }) => path.startsWith(prefix));
}

export function foldersOf(entries: readonly TreeEntry[]): string[] {
  const folders = new Set<string>();
  for (const { path } of entries) {
    for (let folder = parentFolder(path); folder && !folders.has(folder); folder = parentFolder(folder)) {
      folders.add(folder);
    }
  }
  return [...folders].sort(naturalCompare);
}

export function nearestFolder(paths: Iterable<string>, folder: string): string {
  const all = [...paths];
  let current = folder;
  while (current && !all.some((path) => path.startsWith(`${current}/`))) current = parentFolder(current);
  return current;
}

export function relativePath(folder: string, path: string): string {
  const from = folder.split("/").filter(Boolean);
  const to = path.split("/");
  let shared = 0;
  while (shared < from.length && shared < to.length - 1 && from[shared] === to[shared]) shared += 1;
  return [...from.slice(shared).map(() => ".."), ...to.slice(shared)].join("/");
}

export interface IndexedFile {
  entry: TreeEntry;
  path: string;
  name: string;
}

export function indexFiles(entries: readonly TreeEntry[]): IndexedFile[] {
  return entries
    .map((entry) => ({ entry, path: entry.path.toLowerCase(), name: baseName(entry.path).toLowerCase() }))
    .sort((a, b) => naturalCompare(a.path, b.path));
}

const RANKS = 4;

function termRank({ name, path }: IndexedFile, term: string): number | null {
  if (name === term) return 0;
  if (name.startsWith(term)) return 1;
  if (name.includes(term)) return 2;
  return path.includes(term) ? 3 : null;
}

function fileRank(file: IndexedFile, terms: readonly string[]): number | null {
  let worst = 0;
  for (const term of terms) {
    const rank = termRank(file, term);
    if (rank === null) return null;
    worst = Math.max(worst, rank);
  }
  return worst;
}

export function searchFiles(index: readonly IndexedFile[], query: string, folder = ""): FileItem[] {
  const terms = query.toLowerCase().split(/[\s*]+/).filter(Boolean);
  if (terms.length === 0) return [];
  const prefix = folder ? `${folder.toLowerCase()}/` : "";
  const buckets: FileItem[][] = Array.from({ length: RANKS * 2 }, () => []);
  for (const file of index) {
    const rank = fileRank(file, terms);
    if (rank !== null) buckets[rank * 2 + (file.path.startsWith(prefix) ? 0 : 1)].push(fileItem(file.entry));
  }
  return buckets.flat();
}

export function pathBreadcrumbs(path: string): { name: string; path: string }[] {
  const parts = path.split("/").filter(Boolean);
  const crumbs: { name: string; path: string }[] = [];
  let acc = "";
  for (const part of parts) {
    acc = joinPath(acc, part);
    crumbs.push({ name: part, path: acc });
  }
  return crumbs;
}
