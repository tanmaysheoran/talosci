import type { BufferGeometry } from "three";
import type { ScenePart } from "../../core/formatPreview";

export type PartSet = ReadonlySet<number>;

export const NO_PARTS: PartSet = new Set();
export const UNASSIGNED = -1;
export const SOURCE_HIDDEN = "viewport_hidden";

export function faceOwners(parts: readonly ScenePart[], faceCount: number): Int32Array {
  const owners = new Int32Array(faceCount).fill(UNASSIGNED);
  parts.forEach(({ first_triangle: first, triangle_count: count }, part) => owners.fill(part, first, first + count));
  return owners;
}

export function visibleFaces(owners: Int32Array, hidden: PartSet): Uint32Array | null {
  if (!hidden.size) return null;
  const faces = new Uint32Array(owners.length);
  let count = 0;
  for (let face = 0; face < owners.length; face++) {
    if (!hidden.has(owners[face])) faces[count++] = face;
  }
  return faces.subarray(0, count);
}

/** Keeps the visible triangles at the start of the index so drawing and raycasting skip the rest. */
export function drawFaces(geometry: BufferGeometry, complete: ArrayLike<number>, faces: Uint32Array | null): void {
  const index = geometry.index!;
  if (faces) {
    for (let at = 0; at < faces.length; at++) {
      const from = faces[at] * 3;
      index.array[at * 3] = complete[from];
      index.array[at * 3 + 1] = complete[from + 1];
      index.array[at * 3 + 2] = complete[from + 2];
    }
  } else {
    index.array.set(complete);
  }
  index.needsUpdate = true;
  geometry.setDrawRange(0, faces ? faces.length * 3 : Infinity);
}

export function hideParts(hidden: PartSet, parts: Iterable<number>): PartSet {
  return new Set([...hidden, ...parts]);
}

export function showParts(hidden: PartSet, parts: Iterable<number>): PartSet {
  const next = new Set(hidden);
  for (const part of parts) next.delete(part);
  return next.size ? next : NO_PARTS;
}

export function hideOtherParts(count: number, kept: Iterable<number>): PartSet {
  const every = Array.from({ length: count + 1 }, (_, index) => index - 1);
  return showParts(new Set(every), kept);
}

export function hiddenCount(hidden: PartSet): number {
  return hidden.size - (hidden.has(UNASSIGNED) ? 1 : 0);
}

/** Parts hidden when the source file was saved, unless that would leave nothing to look at. */
export function hiddenInSource(parts: readonly ScenePart[]): PartSet {
  const hidden: number[] = [];
  let visible = false;
  parts.forEach(({ properties, triangle_count }, part) => {
    if (!triangle_count) return;
    if (properties?.[SOURCE_HIDDEN] === true) hidden.push(part);
    else visible = true;
  });
  return visible && hidden.length ? new Set(hidden) : NO_PARTS;
}

export function sameParts(first: PartSet, second: PartSet): boolean {
  return first === second || (first.size === second.size && [...first].every((part) => second.has(part)));
}
