import type { ScenePart } from "../../core/formatPreview";
import { sortRows, type SortState } from "../../core/sorting";

export const ROW_HEIGHT = 28;
export const SOURCE_ORDER: SortState = { column: "source", direction: "asc" };
const OVERSCAN = 10;

export interface RowRange {
  first: number;
  last: number;
}

export type Segment = { gap: number } | { row: number };

function searchText({ name, id, material }: ScenePart): string {
  return `${name}\n${id}\n${material ?? ""}`.toLowerCase();
}

export function outlinerOrder(parts: readonly ScenePart[], query: string, sort: SortState): number[] {
  const terms = query.toLowerCase().split(/\s+/).filter(Boolean);
  const rows = [...parts.keys()];
  const matching = terms.length
    ? rows.filter((index) => { const text = searchText(parts[index]); return terms.every((term) => text.includes(term)); })
    : rows;
  return sortRows(matching, sort, {
    source: (index) => index,
    name: (index) => parts[index].name,
    material: (index) => parts[index].material,
    triangles: (index) => parts[index].triangle_count,
  });
}

export function visibleRange(scrollTop: number, height: number, count: number): RowRange {
  const first = Math.min(Math.max(Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN, 0), count);
  return { first, last: Math.min(Math.ceil((scrollTop + height) / ROW_HEIGHT) + OVERSCAN, count) };
}

export function rowSegments(count: number, { first, last }: RowRange, pinned: number): Segment[] {
  const end = Math.min(last, count);
  const start = Math.min(first, end);
  const rows = Array.from({ length: end - start }, (_, index) => start + index);
  if (pinned >= 0 && pinned < start) rows.unshift(pinned);
  if (pinned >= end && pinned < count) rows.push(pinned);
  const segments: Segment[] = [];
  let next = 0;
  for (const row of rows) {
    if (row > next) segments.push({ gap: row - next });
    segments.push({ row });
    next = row + 1;
  }
  if (count > next) segments.push({ gap: count - next });
  return segments;
}

export function scrollTopFor(row: number, scrollTop: number, height: number): number {
  const top = row * ROW_HEIGHT;
  if (top >= scrollTop && top + ROW_HEIGHT <= scrollTop + height) return scrollTop;
  return Math.max(top - Math.max(height - ROW_HEIGHT, 0) / 2, 0);
}
