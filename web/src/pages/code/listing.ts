import type { FileTarget } from "../../core/actions/fileChanges";
import { toTsv } from "../../core/copy";
import { sortRows, type SortState } from "../../core/sorting";
import {
  filesUnder,
  type DirectoryListing,
  type ListingItem,
  type TreeEntry,
} from "../../core/tree";
import { fileType, itemType } from "./fileTypes";

export const NAME_ORDER: SortState = { column: "name", direction: "asc" };
export const ROW_STEP = 500;
export const MATCH_STEP = 200;

const COLUMNS = {
  name: (item: ListingItem) => item.name,
  type: (item: ListingItem) => itemType(item).label,
  size: (item: ListingItem) => item.size,
};

export function sortItems<T extends ListingItem>(items: readonly T[], sort: SortState): T[] {
  return sortRows(items, sort, COLUMNS);
}

export function sortListing({ directories, files }: DirectoryListing, sort: SortState): ListingItem[] {
  return [...sortItems(directories, sort), ...sortItems(files, sort)];
}

export function resolveTargets(paths: readonly string[], entries: readonly TreeEntry[]): FileTarget[] {
  const byPath = new Map(entries.map((entry) => [entry.path, entry]));
  return paths.flatMap((path): FileTarget[] => {
    const entry = byPath.get(path);
    if (entry) return [{ kind: "file", path, files: [entry] }];
    const files = filesUnder(entries, path);
    return files.length > 0 ? [{ kind: "folder", path, files }] : [];
  });
}

export function targetsTable(
  targets: readonly FileTarget[],
  locks: ReadonlyMap<string, { owner: string }>,
): string {
  return toTsv(
    ["Path", "Type", "Size (bytes)", "Locked by"],
    targets.map(({ kind, path, files }) => {
      const sizes = files.map(({ size_bytes: size }) => size);
      const known = sizes.every((size) => typeof size === "number");
      const total = sizes.reduce<number>((sum, size) => sum + (size ?? 0), 0);
      return [path, kind === "folder" ? "Folder" : fileType(path).label, known ? String(total) : "", locks.get(path)?.owner ?? ""];
    }),
  );
}
