import { naturalCompare } from "../../core/sorting";
import type { FileDiff, ParamDiff } from "../../types";
import { groupByPrefix, type PrefixGroup } from "./parameterDiff";

export type ParamOrder = "file" | "change" | "name";

export const PARAM_ORDERS: { value: ParamOrder; label: string }[] = [
  { value: "file", label: "File order" },
  { value: "change", label: "Largest change" },
  { value: "name", label: "Name" },
];

export interface OrderedFile {
  file: FileDiff;
  groups: PrefixGroup[];
}

const KEY = "talosci-param-order";

export function loadParamOrder(): ParamOrder {
  try {
    const saved = window.localStorage.getItem(KEY);
    return PARAM_ORDERS.find(({ value }) => value === saved)?.value ?? "file";
  } catch {
    return "file";
  }
}

export function saveParamOrder(order: ParamOrder): void {
  try {
    window.localStorage.setItem(KEY, order);
  } catch {
  }
}

function magnitude(diff: ParamDiff): number {
  return typeof diff.pct_delta === "number" && Number.isFinite(diff.pct_delta) ? Math.abs(diff.pct_delta) : -1;
}

function largest(file: FileDiff): number {
  return (file.param_diffs ?? []).reduce((most, diff) => Math.max(most, magnitude(diff)), -1);
}

function groupsFor(diffs: ParamDiff[], order: ParamOrder): PrefixGroup[] {
  if (order === "change") {
    const sorted = [...diffs].sort((a, b) => magnitude(b) - magnitude(a));
    return [{
      prefix: null,
      rows: sorted.map((diff) => ({ diff, leaf: diff.key_path === "$" ? "(root)" : diff.key_path })),
    }];
  }
  const groups = groupByPrefix(diffs);
  if (order === "file") return groups;
  return groups
    .map((group) => ({ ...group, rows: [...group.rows].sort((a, b) => naturalCompare(a.leaf, b.leaf)) }))
    .sort((a, b) => naturalCompare(a.prefix ?? "", b.prefix ?? ""));
}

export function orderFiles(files: readonly FileDiff[], order: ParamOrder): OrderedFile[] {
  const sorted = [...files];
  if (order === "change") sorted.sort((a, b) => largest(b) - largest(a));
  if (order === "name") sorted.sort((a, b) => naturalCompare(a.path, b.path));
  return sorted.map((file) => ({ file, groups: groupsFor(file.param_diffs ?? [], order) }));
}

export function rowId(filePath: string, keyPath: string): string {
  return `${filePath}::${keyPath}`;
}

export function stepChange(count: number, current: number, step: 1 | -1): number | null {
  if (count === 0) return null;
  if (current < 0) return step === 1 ? 0 : count - 1;
  return (current + step + count) % count;
}
