import { Box3, Vector3 } from "three";
import type { PartSurface } from "./partSurface";
import { UNASSIGNED, type PartSet } from "./partVisibility";

const STANDS_OUT = 20;
const NEAR_LIMIT = 1_000;

export interface FramedPart {
  box: Box3;
  triangles: number;
}

function middleOf(parts: readonly FramedPart[], half: number): Vector3 {
  const centers = parts.map(({ box, triangles }) => ({ center: box.getCenter(new Vector3()), triangles }));
  const middle = [0, 1, 2].map((axis) => {
    centers.sort((a, b) => a.center.getComponent(axis) - b.center.getComponent(axis));
    let passed = 0;
    return centers.find(({ triangles }) => (passed += triangles) >= half)!.center.getComponent(axis);
  });
  return new Vector3().fromArray(middle);
}

export function farthestFrom(point: Vector3, { min, max }: Box3): number {
  return Math.hypot(...(["x", "y", "z"] as const).map((axis) =>
    Math.max(Math.abs(min[axis] - point[axis]), Math.abs(max[axis] - point[axis]))));
}

/**
 * Leaves ground planes, sky domes and strays out of the first view. Walks outwards from where most triangles are and stops
 * at a part that reaches over 20 times further than all before it, once those hold most of the triangles.
 */
export function mainParts<Part extends FramedPart>(parts: readonly Part[]): Part[] {
  const solid = parts.filter(({ box, triangles }) => triangles > 0 && !box.isEmpty());
  if (solid.length < 2) return solid;
  const half = solid.reduce((sum, { triangles }) => sum + triangles, 0) / 2;
  const middle = middleOf(solid, half);
  const outwards = solid
    .map((part) => ({ part, reach: farthestFrom(middle, part.box) }))
    .sort((a, b) => a.reach - b.reach);
  let passed = 0;
  const end = outwards.findIndex(({ part, reach }, index) => {
    const before = index ? outwards[index - 1].reach : 0;
    if (before > 0 && reach > STANDS_OUT * before && passed > half) return true;
    passed += part.triangles;
    return false;
  });
  return end < 0 ? solid : outwards.slice(0, end).map(({ part }) => part);
}

function around(parts: readonly FramedPart[]): Box3 {
  return parts.reduce((box, part) => box.union(part.box), new Box3());
}

/** Bounds of everything visible and of the parts the first view frames. Both are empty when nothing is visible. */
export function sceneBounds(
  { parts, unassigned, boxOf }: Pick<PartSurface, "parts" | "unassigned" | "boxOf">, hidden: PartSet,
): { visible: Box3; main: Box3 } {
  const shown = [UNASSIGNED, ...parts.keys()].filter((part) => !hidden.has(part)).map((part) =>
    ({ box: boxOf(part), triangles: part === UNASSIGNED ? unassigned : parts[part].triangle_count }));
  return { visible: around(shown), main: around(mainParts(shown)) };
}

/** Near and far planes that keep all of `box` while spending depth precision around the orbit target. */
export function depthRange(position: Vector3, target: Vector3, box: Box3): { near: number; far: number } {
  const near = Math.max(box.distanceToPoint(position) / 2, position.distanceTo(target) / NEAR_LIMIT, 1e-6);
  return { near, far: Math.max(farthestFrom(position, box) * 1.01, near * 2) };
}
