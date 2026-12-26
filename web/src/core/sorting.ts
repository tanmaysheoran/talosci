import { useCallback, useState } from "react";

export interface SortState {
  column: string;
  direction: "asc" | "desc";
}

export type SortValue = string | number | null | undefined;

const collator = new Intl.Collator(undefined, { numeric: true, sensitivity: "accent" });
const KEY_PREFIX = "talosci-sort:";

export function naturalCompare(a: string, b: string): number {
  return collator.compare(a, b);
}

function isMissing(value: SortValue): value is null | undefined {
  return value === null || value === undefined || Number.isNaN(value);
}

function compareValues(a: string | number, b: string | number): number {
  if (typeof a === "number" && typeof b === "number") return a === b ? 0 : a < b ? -1 : 1;
  return naturalCompare(String(a), String(b));
}

export function sortRows<T>(
  rows: readonly T[],
  sort: SortState,
  columns: Record<string, (row: T) => SortValue>,
): T[] {
  if (!Object.hasOwn(columns, sort.column)) return [...rows];
  const read = columns[sort.column];
  const sign = sort.direction === "desc" ? -1 : 1;
  return rows
    .map((row) => ({ row, value: read(row) }))
    .sort((a, b) => {
      const missingA = isMissing(a.value);
      const missingB = isMissing(b.value);
      if (missingA || missingB) return Number(missingA) - Number(missingB);
      return sign * compareValues(a.value as string | number, b.value as string | number);
    })
    .map(({ row }) => row);
}

export function nextSort(current: SortState, column: string, initial: SortState): SortState {
  if (current.column === column) {
    return { column, direction: current.direction === "asc" ? "desc" : "asc" };
  }
  return { column, direction: column === initial.column ? initial.direction : "asc" };
}

export function parseSort(saved: string | null): SortState | null {
  if (!saved) return null;
  try {
    const value = JSON.parse(saved) as Partial<SortState> | null;
    if (typeof value?.column !== "string" || !value.column) return null;
    if (value.direction !== "asc" && value.direction !== "desc") return null;
    return { column: value.column, direction: value.direction };
  } catch {
    return null;
  }
}

export function loadSort(storageKey: string, initial: SortState): SortState {
  try {
    return parseSort(window.localStorage.getItem(KEY_PREFIX + storageKey)) ?? initial;
  } catch {
    return initial;
  }
}

export function saveSort(storageKey: string, sort: SortState): void {
  try {
    window.localStorage.setItem(KEY_PREFIX + storageKey, JSON.stringify(sort));
  } catch {
  }
}

export function useSort(
  storageKey: string,
  initial: SortState,
): { sort: SortState; toggle: (column: string) => void } {
  const [state, setState] = useState(() => ({ storageKey, sort: loadSort(storageKey, initial) }));
  const current = state.storageKey === storageKey
    ? state
    : { storageKey, sort: loadSort(storageKey, initial) };
  if (current !== state) setState(current);
  const { sort } = current;
  const { column: initialColumn, direction: initialDirection } = initial;

  const toggle = useCallback((column: string) => {
    const next = nextSort(sort, column, { column: initialColumn, direction: initialDirection });
    saveSort(storageKey, next);
    setState({ storageKey, sort: next });
  }, [sort, storageKey, initialColumn, initialDirection]);

  return { sort, toggle };
}
