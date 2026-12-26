import { Box3, PerspectiveCamera, Vector3 } from "three";
import { describe, expect, it } from "vitest";
import { boxGlbWithoutNormals } from "../../../e2e/engineeringFixtures";
import type { FormatScene } from "../../core/formatPreview";
import { depthRange, farthestFrom, mainParts, sceneBounds } from "./framing";
import { parseGlb } from "./glbScene";
import { glbSurface, nativeSurface } from "./partSurface";
import { NO_PARTS, UNASSIGNED } from "./partVisibility";

type Corner = [number, number, number];
const part = (name: string, triangles: number, min: Corner, max: Corner) =>
  ({ name, triangles, box: new Box3(new Vector3(...min), new Vector3(...max)) });
const cube = (name: string, triangles: number, half: number, [x, y, z]: Corner = [0, 0, 0]) =>
  part(name, triangles, [x - half, y - half, z - half], [x + half, y + half, z + half]);
const names = (parts: ReturnType<typeof part>[]) => mainParts(parts).map(({ name }) => name).sort();

const dragon = part("dragon", 36_656, [-13.13, -6.9, 0.52], [13.15, 11.73, 5.8]);
const lamp = part("lamp", 960, [-27.02, -22.19, 18.36], [-10.63, -5.81, 34.74]);
const ground = part("ground", 8_192, [-12_450, -12_450, 0.52], [12_450, 12_450, 0.52]);

describe("first view", () => {
  it("leaves out a ground plane whatever its order, and keeps a nearby lamp", () => {
    expect(names([ground, dragon, lamp])).toEqual(["dragon", "lamp"]);
    expect(names([lamp, dragon, ground])).toEqual(["dragon", "lamp"]);
  });

  it("leaves out a ground plane together with a sky dome, and an off-centre plane", () => {
    expect(names([dragon, ground, cube("sky", 2_000, 20_000)])).toEqual(["dragon"]);
    expect(names([dragon, part("corner", 2, [-100, -100, 0], [24_000, 24_000, 0])])).toEqual(["dragon"]);
  });

  it("leaves out a small part that sits far away", () => {
    expect(names([dragon, lamp, cube("stray", 12, 1, [50_000, 0, 0])])).toEqual(["dragon", "lamp"]);
  });

  it("frames the body rather than a small detail on it", () => {
    expect(names([cube("body", 40_000, 500), cube("screw", 900, 1)])).toEqual(["body", "screw"]);
    expect(names([cube("body", 40_000, 500), cube("screw", 900, 1, [500, 0, 0])])).toEqual(["body", "screw"]);
  });

  it("keeps everything when no part stands out", () => {
    const row = Array.from({ length: 200 }, (_, index) => cube(`p${index}`, 12, 1, [index * 40, 0, 0]));
    expect(mainParts(row)).toHaveLength(200);
    expect(names([dragon, cube("room", 12, 100)])).toEqual(["dragon", "room"]);
    expect(names([cube("a", 12, 1), cube("b", 12, 1, [90_000, 0, 0])])).toEqual(["a", "b"]);
  });

  it("never drops a single part and ignores parts without a surface", () => {
    expect(names([ground])).toEqual(["ground"]);
    expect(mainParts([])).toEqual([]);
    expect(mainParts([{ box: new Box3(), triangles: 0 }])).toEqual([]);
    expect(names([part("point", 90, [1, 1, 1], [1, 1, 1]), dragon])).toEqual(["dragon", "point"]);
  });
});

describe("scene bounds", () => {
  it("measures a GLB, whose surfaces all belong to parts", async () => {
    const surface = glbSurface(await parseGlb(boxGlbWithoutNormals([1, 2, 3], [192, 64, 32]).buffer as ArrayBuffer), 0x888888);
    expect(surface.unassigned).toBe(0);
    expect(surface.boxOf(UNASSIGNED).isEmpty()).toBe(true);
    const { visible, main } = sceneBounds(surface, NO_PARTS);
    expect(visible.getSize(new Vector3()).toArray()).toEqual([2, 4, 6]);
    expect(main).toEqual(visible);
    expect(sceneBounds(surface, new Set([0])).visible.isEmpty()).toBe(true);
    surface.dispose();
  });

  it("counts native surfaces outside any part until they are hidden", () => {
    const triangle = (x: number) => [x, 0, 0, x + 1, 0, 0, x, 1, 0];
    const surface = nativeSurface({
      objects: [{ id: "a", name: "A", first_triangle: 0, triangle_count: 1 }],
      geometry: { positions: [...triangle(0), ...triangle(9)], indices: [0, 1, 2, 3, 4, 5] },
    } as unknown as FormatScene, 0x888888);
    expect(sceneBounds(surface, NO_PARTS).visible.max.x).toBe(10);
    expect(sceneBounds(surface, new Set([UNASSIGNED])).visible.max.x).toBe(1);
    expect(sceneBounds(surface, new Set([0])).visible.min.x).toBe(9);
    surface.dispose();
  });
});

describe("depth range", () => {
  const scene = dragon.box.clone().union(ground.box);
  const target = new Vector3(0, 2, 3);

  it.each([3, 60, 2_000, 60_000, 300_000])("keeps the whole scene and enough precision from %d units away", (distance) => {
    const position = target.clone().addScaledVector(new Vector3(1, -1.4, 1).normalize(), distance);
    const { near, far } = depthRange(position, target, scene);
    expect(near).toBeGreaterThan(0);
    expect(near).toBeLessThanOrEqual(Math.max(scene.distanceToPoint(position), distance / 1_000));
    expect(far).toBeGreaterThan(farthestFrom(position, scene));

    const camera = new PerspectiveCamera(36, 1.6, near, far);
    const depth = (z: number) => new Vector3(0, 0, -z).applyMatrix4(camera.projectionMatrix).z;
    const steps = ((depth(distance * 1.0005) - depth(distance * 0.9995)) / 2) * 2 ** 24;
    expect(steps).toBeGreaterThan(10);
  });

  it("stays valid inside a point-sized scene", () => {
    const origin = new Vector3();
    const { near, far } = depthRange(origin, origin, new Box3(origin, origin));
    expect(near).toBeGreaterThan(0);
    expect(far).toBeGreaterThan(near);
  });
});
