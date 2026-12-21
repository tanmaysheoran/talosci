import { humanizeKeyPath } from "../../core/formatLabel";
import type { FileDiff, ParamDiff } from "../../types";
import {
  formatScalar,
  isNumericGrid,
  isNumericVector,
  isRecordArray,
  isStructuredValue,
} from "./ParameterValue";

export type ParamRowKind = "scalar" | "vector" | "grid" | "records" | "structured";

export interface PrefixGroupRow {
  leaf: string;
  diff: ParamDiff;
}

export interface PrefixGroup {
  prefix: string | null;
  rows: PrefixGroupRow[];
}

export function splitFiles(files: FileDiff[]): { inputs: FileDiff[]; outputs: FileDiff[] } {
  const inputs: FileDiff[] = [];
  const outputs: FileDiff[] = [];
  for (const file of files) {
    if (!file.param_diffs || file.param_diffs.length === 0) continue;
    if (file.path.startsWith("build/")) {
      outputs.push(file);
    } else {
      inputs.push(file);
    }
  }
  return { inputs, outputs };
}

export function groupByPrefix(diffs: ParamDiff[]): PrefixGroup[] {
  const prefixCounts = new Map<string, number>();
  const parsed = diffs.map((diff) => {
    const key = diff.key_path;
    const lastDot = key.lastIndexOf(".");
    if (lastDot > 0) {
      const prefix = key.slice(0, lastDot);
      const leaf = key.slice(lastDot + 1);
      prefixCounts.set(prefix, (prefixCounts.get(prefix) ?? 0) + 1);
      return { diff, prefix, leaf };
    }
    return { diff, prefix: null as string | null, leaf: key === "$" ? "(root)" : key };
  });

  const rootRows: PrefixGroupRow[] = [];
  const groupOrder: string[] = [];
  const groupMap = new Map<string, PrefixGroupRow[]>();

  for (const item of parsed) {
    if (item.prefix !== null && (prefixCounts.get(item.prefix) ?? 0) >= 2) {
      let bucket = groupMap.get(item.prefix);
      if (!bucket) {
        bucket = [];
        groupMap.set(item.prefix, bucket);
        groupOrder.push(item.prefix);
      }
      bucket.push({ leaf: item.leaf, diff: item.diff });
    } else {
      rootRows.push({
        leaf: item.diff.key_path === "$" ? "(root)" : item.diff.key_path,
        diff: item.diff,
      });
    }
  }

  const groups: PrefixGroup[] = [];
  if (rootRows.length > 0) {
    groups.push({ prefix: null, rows: rootRows });
  }
  for (const prefix of groupOrder) {
    groups.push({ prefix, rows: groupMap.get(prefix)! });
  }
  return groups;
}

export function classify(diff: ParamDiff): ParamRowKind {
  const { old_value: oldVal, new_value: newVal } = diff;
  if (
    isNumericGrid(oldVal) &&
    isNumericGrid(newVal) &&
    oldVal.length === newVal.length &&
    oldVal[0].length === newVal[0].length
  ) {
    return "grid";
  }
  if (
    isNumericVector(oldVal) &&
    isNumericVector(newVal) &&
    oldVal.length === newVal.length &&
    oldVal.length <= 4
  ) {
    return "vector";
  }
  if (isRecordArray(oldVal) && isRecordArray(newVal) && oldVal.length === newVal.length) {
    return "records";
  }
  if (isStructuredValue(oldVal) || isStructuredValue(newVal)) {
    return "structured";
  }
  return "scalar";
}

export function formatPair(a: number, b: number): [string, string] {
  if (a === b || !Number.isFinite(a) || !Number.isFinite(b)) {
    return [formatScalar(a), formatScalar(b)];
  }
  const initialA = formatScalar(a);
  const initialB = formatScalar(b);
  if (initialA !== initialB) {
    return [initialA, initialB];
  }
  for (let p = 6; p <= 12; p += 1) {
    const strA = Number(a.toPrecision(p)).toString();
    const strB = Number(b.toPrecision(p)).toString();
    if (strA !== strB) {
      return [strA, strB];
    }
  }
  return [String(a), String(b)];
}

export function formatPct(p: number): string {
  if (!Number.isFinite(p)) return "—";
  if (p === 0) return "0.0%";
  const abs = Math.abs(p);
  const sign = p > 0 ? "+" : "-";
  if (abs >= 0.1) return `${sign}${abs.toFixed(1)}%`;
  if (abs >= 0.001) return `${sign}${abs.toFixed(3)}%`;
  return `${sign}<0.001%`;
}

export function isNegligible(diff: ParamDiff): boolean {
  return (
    typeof diff.pct_delta === "number" &&
    Number.isFinite(diff.pct_delta) &&
    Math.abs(diff.pct_delta) < 0.01
  );
}

export function barFraction(
  pct: number,
  maxAbsPct: number,
): { fraction: number; clipped: boolean } {
  const cap = Math.min(Math.max(maxAbsPct, 0), 100);
  if (cap <= 0 || !Number.isFinite(pct)) {
    return { fraction: 0, clipped: false };
  }
  const abs = Math.abs(pct);
  return {
    fraction: Math.min(abs, cap) / cap,
    clipped: abs > cap,
  };
}

export function gridDelta(
  oldGrid: number[][],
  newGrid: number[][],
): { delta: number[][]; mean: number; maxAbs: number } {
  let sum = 0;
  let count = 0;
  let maxAbs = 0;
  const delta = newGrid.map((row, r) =>
    row.map((val, c) => {
      const d = val - oldGrid[r][c];
      sum += d;
      count += 1;
      const abs = Math.abs(d);
      if (abs > maxAbs) maxAbs = abs;
      return d;
    }),
  );
  return { delta, mean: count > 0 ? sum / count : 0, maxAbs };
}

export function tintBucket(value: number, maxAbs: number): number {
  if (maxAbs <= 0 || value === 0 || !Number.isFinite(value)) return 0;
  const ratio = Math.min(Math.abs(value) / maxAbs, 1);
  const mag = Math.max(1, Math.min(5, Math.ceil(ratio * 5)));
  return value > 0 ? mag : -mag;
}

export interface RecordCellDiff {
  old: unknown;
  new: unknown;
  changed: boolean;
}

export function diffRecords(
  oldRecords: Record<string, unknown>[],
  newRecords: Record<string, unknown>[],
): {
  columns: string[];
  changedColumns: Set<string>;
  cells: RecordCellDiff[][];
} {
  const seen = new Set<string>();
  const columns: string[] = [];
  for (const rec of [...newRecords, ...oldRecords]) {
    for (const key of Object.keys(rec)) {
      if (!seen.has(key)) {
        seen.add(key);
        columns.push(key);
      }
    }
  }

  const changedColumns = new Set<string>();
  const cells: RecordCellDiff[][] = newRecords.map((newRec, rowIdx) => {
    const oldRec = oldRecords[rowIdx] ?? {};
    return columns.map((col) => {
      const oldVal = oldRec[col];
      const newVal = newRec[col];
      const changed = !Object.is(oldVal, newVal);
      if (changed) changedColumns.add(col);
      return { old: oldVal, new: newVal, changed };
    });
  });

  return { columns, changedColumns, cells };
}

export function filterDiffs(
  files: FileDiff[],
  query: string,
  hideNegligible: boolean,
): FileDiff[] {
  const needle = query.trim().toLowerCase();
  const out: FileDiff[] = [];
  for (const file of files) {
    const diffs = file.param_diffs;
    if (!diffs || diffs.length === 0) continue;
    const matched = diffs.filter((diff) => {
      if (hideNegligible && isNegligible(diff)) return false;
      if (!needle) return true;
      return `${file.path} ${diff.key_path} ${humanizeKeyPath(diff.key_path)}`.toLowerCase().includes(needle);
    });
    if (matched.length > 0) {
      out.push({ ...file, param_diffs: matched });
    }
  }
  return out;
}

export function largestPctDiff(diffs: ParamDiff[]): ParamDiff | null {
  let best: ParamDiff | null = null;
  let bestAbs = -1;
  for (const diff of diffs) {
    if (typeof diff.pct_delta === "number" && Number.isFinite(diff.pct_delta)) {
      const abs = Math.abs(diff.pct_delta);
      if (abs > bestAbs) {
        bestAbs = abs;
        best = diff;
      }
    }
  }
  return best;
}

export function tintClass(bucket: number): string {
  if (bucket > 0) return `tint-pos-${bucket}`;
  if (bucket < 0) return `tint-neg-${Math.abs(bucket)}`;
  return "tint-zero";
}
