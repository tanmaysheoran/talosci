import { BoxGeometry, BufferAttribute, BufferGeometry, Mesh, MeshBasicMaterial, Raycaster, Vector3 } from "three";
import { describe, expect, it } from "vitest";
import type { FormatScene, ScenePart } from "../../core/formatPreview";
import { glbSurface, nativeSurface, type SceneDisplay } from "./partSurface";
import {
  drawFaces, faceOwners, hiddenCount, hiddenInSource, hideOtherParts, hideParts, NO_PARTS, sameParts, showParts, UNASSIGNED,
  visibleFaces,
} from "./partVisibility";
import { boxEdges, partBox } from "./sceneGeometry";

const part = (first_triangle: number, triangle_count: number): ScenePart =>
  ({ id: `part-${first_triangle}`, name: `Part ${first_triangle}`, first_triangle, triangle_count });
const sorted = (set: ReadonlySet<number>) => [...set].sort((a, b) => a - b);

describe("part visibility", () => {
  it("hides, isolates and shows parts without changing the previous set", () => {
    const hidden = hideParts(NO_PARTS, [1, 3]);
    expect(sorted(hidden)).toEqual([1, 3]);
    expect(sorted(hideParts(hidden, [3, 4]))).toEqual([1, 3, 4]);
    expect(sorted(showParts(hidden, [1]))).toEqual([3]);
    expect(showParts(hidden, [1, 3])).toBe(NO_PARTS);
    expect(sorted(hidden)).toEqual([1, 3]);
    expect(NO_PARTS.size).toBe(0);
  });

  it("isolates several parts and leaves out surfaces that belong to no part", () => {
    const hidden = hideOtherParts(5, [1, 3]);
    expect(sorted(hidden)).toEqual([UNASSIGNED, 0, 2, 4]);
    expect(hiddenCount(hidden)).toBe(3);
    expect(hiddenCount(NO_PARTS)).toBe(0);
  });

  it("starts with the parts the source file had hidden", () => {
    const saved = (viewport_hidden?: string | boolean, count = 1) =>
      ({ ...part(0, count), properties: viewport_hidden === undefined ? undefined : { viewport_hidden } });
    expect(sorted(hiddenInSource([saved(), saved(true), saved(false), saved("true"), saved(true)]))).toEqual([1, 4]);
    expect(hiddenInSource([saved(true), saved(true)])).toBe(NO_PARTS);
    expect(hiddenInSource([saved(true), saved(undefined, 0)])).toBe(NO_PARTS);
    expect(hiddenInSource([saved(), saved()])).toBe(NO_PARTS);
    expect(sameParts(new Set([1, 4]), new Set([4, 1]))).toBe(true);
    expect(sameParts(new Set([1, 4]), new Set([1, 5]))).toBe(false);
    expect(sameParts(new Set([1]), new Set([1, 4]))).toBe(false);
  });

  it("lists visible faces in source order for unordered part ranges", () => {
    const owners = faceOwners([part(3, 2), part(0, 2), part(0, 0)], 6);
    expect([...owners]).toEqual([1, 1, UNASSIGNED, 0, 0, UNASSIGNED]);
    expect(visibleFaces(owners, NO_PARTS)).toBeNull();
    expect([...visibleFaces(owners, new Set([1]))!]).toEqual([2, 3, 4, 5]);
    expect([...visibleFaces(owners, hideOtherParts(3, [0]))!]).toEqual([3, 4]);
    expect([...visibleFaces(owners, new Set([UNASSIGNED, 0, 1]))!]).toEqual([]);
  });

  it("rewrites one index buffer in place and restores it", () => {
    const complete = Uint16Array.of(0, 1, 2, 3, 4, 5, 6, 7, 8);
    const geometry = new BufferGeometry().setIndex(new BufferAttribute(complete.slice(), 1));
    const index = geometry.index!;
    drawFaces(geometry, complete, Uint32Array.of(0, 2));
    expect(geometry.index).toBe(index);
    expect([...index.array].slice(0, 6)).toEqual([0, 1, 2, 6, 7, 8]);
    expect(geometry.drawRange).toEqual({ start: 0, count: 6 });
    expect(index.version).toBe(1);
    drawFaces(geometry, complete, null);
    expect([...index.array]).toEqual([...complete]);
    expect(geometry.drawRange.count).toBe(Infinity);
  });
});

describe("native part surface", () => {
  const corner = [0, 0, 1, 0, 0, 1];
  const triangle = (x: number) => [0, 1, 2].flatMap((at) => [x + corner[at * 2], corner[at * 2 + 1], 0]);
  const scene = {
    schema: "talos.scene.v1", units: "mm",
    objects: [part(0, 1), part(2, 1), part(1, 1)],
    geometry: { positions: [0, 2, 4, 6].flatMap(triangle), indices: Array.from({ length: 12 }, (_, index) => index) },
    fields: [{ name: "Load", association: "face", unit: "N", values: [1, 2, 3, 4] }],
  } as unknown as FormatScene;
  const surface = nativeSurface(scene, 0x888888);
  const show = (change: Partial<SceneDisplay>) => surface.show({
    field: undefined, original: false, wireframe: false, hidden: NO_PARTS, selected: NO_PARTS, ...change,
  });
  const pick = (x: number) => {
    const [hit] = new Raycaster(new Vector3(x + 0.2, 0.2, 5), new Vector3(0, 0, -1)).intersectObject(surface.root);
    return hit ? surface.locate(hit) : null;
  };

  it.each([["the surface", undefined], ["a field", scene.fields![0]]])("skips hidden parts while picking %s", (_, field) => {
    show({ field });
    expect([0, 2, 4, 6].map(pick)).toEqual([
      { part: 0, face: 0 }, { part: 2, face: 1 }, { part: 1, face: 2 }, { part: UNASSIGNED, face: 3 },
    ]);
    show({ field, hidden: new Set([0, 1]) });
    expect([0, 2, 4, 6].map(pick)).toEqual([null, { part: 2, face: 1 }, null, { part: UNASSIGNED, face: 3 }]);
    show({ field, hidden: hideOtherParts(3, [1]) });
    expect([0, 2, 4, 6].map(pick)).toEqual([null, null, { part: 1, face: 2 }, null]);
  });

  it("measures surfaces that belong to no part", () => {
    expect(surface.unassigned).toBe(1);
    expect(surface.boxOf(UNASSIGNED).min.x).toBe(6);
    expect(surface.boxOf(UNASSIGNED).max.x).toBe(7);
    expect(surface.boxOf(0).max.x).toBe(1);
  });

  it("builds field geometry from every face even when parts are already hidden", () => {
    const fresh = nativeSurface(scene, 0x888888);
    const mesh = fresh.root as Mesh<BufferGeometry, MeshBasicMaterial>;
    const display = { original: false, wireframe: true, hidden: new Set([0]), selected: NO_PARTS };
    fresh.show({ ...display, field: undefined });
    fresh.show({ ...display, field: scene.fields![0] });
    expect(mesh.geometry.getAttribute("position").count).toBe(12);
    expect(mesh.geometry.drawRange.count).toBe(9);
    expect(mesh.material.wireframe).toBe(true);
    fresh.show({ ...display, field: undefined, hidden: NO_PARTS });
    expect(mesh.geometry.drawRange.count).toBe(Infinity);
    fresh.dispose();
  });

  it("outlines each selected part instead of the space between them", () => {
    const edges = boxEdges([partBox(scene, 0), partBox(scene, 1)]);
    expect(edges.length).toBe(2 * 24 * 3);
    const xs = Array.from(edges).filter((_, index) => index % 3 === 0);
    expect(new Set(xs)).toEqual(new Set([0, 1, 4, 5]));
    expect(boxEdges([partBox(scene, 9)]).length).toBe(0);
  });
});

describe("GLB part surface", () => {
  it("hides a parent mesh without its children and keeps authored materials", () => {
    const authored = new MeshBasicMaterial({ wireframe: true });
    const plain = new MeshBasicMaterial();
    const parent = new Mesh(new BoxGeometry(1, 1, 1), authored);
    const child = new Mesh(new BoxGeometry(1, 1, 1), plain);
    child.position.x = 4;
    parent.add(child);
    const model = {
      root: parent, dispose: () => undefined,
      parts: [parent, child].map((object, index) => ({ object, source: object.material, description: part(index, 12) })),
    } as unknown as Parameters<typeof glbSurface>[0];
    const surface = glbSurface(model, 0x888888);
    const pick = (x: number) => {
      const [hit] = new Raycaster(new Vector3(x, 0, 5), new Vector3(0, 0, -1)).intersectObject(surface.root, true);
      return hit ? surface.locate(hit).part : null;
    };
    const display = { field: undefined, original: true, wireframe: false, hidden: NO_PARTS, selected: NO_PARTS };
    surface.show(display);
    expect([0, 4].map(pick)).toEqual([0, 1]);
    surface.show({ ...display, hidden: new Set([0]) });
    expect([0, 4].map(pick)).toEqual([null, 1]);
    surface.show({ ...display, hidden: new Set([1]), wireframe: true });
    expect([0, 4].map(pick)).toEqual([0, null]);
    expect([authored.wireframe, plain.wireframe]).toEqual([true, true]);
    surface.show(display);
    expect([0, 4].map(pick)).toEqual([0, 1]);
    expect([authored.wireframe, plain.wireframe]).toEqual([true, false]);
    expect(surface.boxOf(1).min.x).toBeCloseTo(3.5);
    expect(surface.boxOf(0).max.x).toBeCloseTo(0.5);
  });
});
