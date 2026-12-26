import * as THREE from "three";
import { afterEach, describe, expect, it, vi } from "vitest";
import { sheetMesh } from "../../../core/previewFixture";
import type { MeshGeomDiff, SurfaceFieldMesh } from "../../../types";
import { deviationColors, deviationToRgb, vertexDeviations } from "./deviation";
import {
  applySurfaceColor, buildBufferGeometry, buildScalarFieldGeometry, mergeLimits, MISSING_VALUE_RGB, sourceColorAttribute,
} from "./meshGeometry";
import { createProbeScheduler, disposeGroup, faceAverage, frameModel, type FramedContext } from "./studio";
import { presetPosition } from "./views";

const GREY: [number, number, number] = [0.25, 0.25, 0.25];

describe("scalar fields", () => {
  const field = (values: (number | null)[], min: number | null = 1, max: number | null = 3): SurfaceFieldMesh => ({
    name: "wall", vertex_count: 3, triangle_count: 1, positions: [0, 0, 0, 1, 0, 0, 0, 1, 0], indices: [0, 1, 2],
    bbox_min: [0, 0, 0], bbox_max: [1, 1, 0], fields: { cp: { label: "Cp", unit: "", min, max, values } },
  });
  const face = { a: 0, b: 1, c: 2 } as THREE.Face;

  it("keeps null, non-finite and absent values distinct from zero", () => {
    for (const values of [[1, null, 0], [1, NaN, 0], [1]]) {
      const { geometry, vertexValues } = buildScalarFieldGeometry(field(values), "cp", "viridis");
      expect(vertexValues[0]).toBe(1);
      expect(vertexValues[1]).toBeNaN();
      const colors = geometry.getAttribute("color");
      MISSING_VALUE_RGB.forEach((value, axis) => expect(colors.getComponent(1, axis)).toBeCloseTo(value));
      expect(faceAverage(vertexValues, face)).toBeNull();
    }
    expect(faceAverage(buildScalarFieldGeometry(field([0, 0, 0], 0, 0), "cp", "viridis").vertexValues, face)).toBe(0);
    expect(buildScalarFieldGeometry(field([1, 2, 3]), "missing", "viridis").vertexValues.every(Number.isNaN)).toBe(true);
  });

  it("does not turn unreported limits into zero", () => {
    expect(mergeLimits({ min: 4, max: 9 }, { min: null, max: 12 })).toEqual({ min: 4, max: 12 });
    expect(mergeLimits({ min: null, max: null }, { min: null, max: NaN })).toEqual({ min: null, max: null });
  });
});

describe("surface colors", () => {
  it("shares typed arrays and converts source colors from sRGB", () => {
    const mesh = { ...sheetMesh(1, 1, [1, 0.5, 0]), positions: new Float32Array([0, 0, 0, 1, 0, 0, 0, 1, 0]) };
    expect(buildBufferGeometry(mesh).getAttribute("position").array).toBe(mesh.positions);
    const colors = sourceColorAttribute(mesh)!;
    expect(colors.getX(0)).toBe(1);
    expect(colors.getY(0)).toBeCloseTo(0.214, 3);
    expect(colors.getZ(0)).toBe(0);
    expect(sourceColorAttribute(sheetMesh(1))).toBeNull();
    expect(sourceColorAttribute({ ...mesh, vertex_colors: [1, 0, 0] })).toBeNull();
  });

  it("switches between source, comparison and neutral colors without losing any", () => {
    const mesh = sheetMesh(1, 1, [1, 0, 0]);
    const surface = new THREE.Mesh(buildBufferGeometry(mesh), new THREE.MeshStandardMaterial());
    const source = sourceColorAttribute(mesh)!;
    const heat = deviationColors(new Float32Array([0, 1, 2]), 2, GREY);
    applySurfaceColor(surface, source, 0x112233);
    expect(surface.geometry.getAttribute("color")).toBe(source);
    expect(surface.material).toMatchObject({ vertexColors: true });
    applySurfaceColor(surface, heat, 0x112233);
    expect(surface.geometry.getAttribute("color")).toBe(heat);
    expect(source.getX(0)).toBe(1);
    applySurfaceColor(surface, null, 0x112233);
    expect(surface.material.vertexColors).toBe(false);
    expect(surface.material.color.getHex()).toBe(0x112233);
  });
});

describe("comparison deviations", () => {
  const diff = (change: Partial<MeshGeomDiff>) => ({ geometry_identical: false, max_dev_mm: 4, ...change }) as MeshGeomDiff;
  const base = sheetMesh(4);
  const head = { ...base, positions: Array.from(base.positions, (value, i) => (i === 2 ? 4 : value)) };

  it("colors moved vertices and leaves shared vertices unchanged", () => {
    const values = vertexDeviations(head, base, diff({ heatmap_samples: [[[0, 0, 4], 4], [[400, 400, 0], 1]] }));
    expect(values[0]).toBe(4);
    expect(Array.from(values.slice(1))).toEqual(Array(11).fill(0));
    const colors = deviationColors(values, 4, GREY);
    expect([colors.getX(0), colors.getX(1)]).toEqual([expect.closeTo(0.94), expect.closeTo(0.25)]);
  });

  it("limits changes to the reported region", () => {
    const samples: MeshGeomDiff["heatmap_samples"] = [[[0, 0, 4], 4]];
    const values = vertexDeviations(head, base, diff({
      heatmap_samples: samples, change_bbox_min: [100, 100, 0], change_bbox_max: [200, 200, 0],
    }));
    expect(values.every((value) => value === 0)).toBe(true);
  });

  it("reports zero only for identical geometry, not for missing samples", () => {
    expect(vertexDeviations(head, base, diff({ geometry_identical: true })).every((value) => value === 0)).toBe(true);
    const unknown = vertexDeviations(head, base, diff({ heatmap_samples: [] }));
    expect(unknown.every(Number.isNaN)).toBe(true);
    expect(deviationToRgb(NaN, GREY)).toBe(GREY);
  });
});

describe("viewport", () => {
  afterEach(() => vi.useRealTimers());

  function context(): FramedContext {
    return {
      camera: new THREE.PerspectiveCamera(),
      controls: { target: new THREE.Vector3(), update: vi.fn() } as unknown as FramedContext["controls"],
      animTarget: null, center: new THREE.Vector3(), radius: 1, minZ: 0, framedKey: null,
    };
  }
  const box = (size: number, offset = 0) =>
    new THREE.Box3(new THREE.Vector3(offset, 0, 0), new THREE.Vector3(offset + size, size, size));

  it("keeps the camera while one model is refined and resets it for another", () => {
    const ctx = context();
    expect(frameModel(ctx, box(400), "wing")).toBe(true);
    ctx.camera.position.set(1, 2, 3);
    expect(frameModel(ctx, box(402), "wing")).toBe(false);
    expect(ctx.camera.position.toArray()).toEqual([1, 2, 3]);
    expect(ctx.center.x).toBe(201);
    expect(frameModel(ctx, box(402), "flap")).toBe(true);
    expect(frameModel(ctx, box(402))).toBe(true);
    expect(frameModel(ctx, box(402))).toBe(true);
  });

  it.each([
    { size: [100, 60, 2100], aspect: 1.8 },
    { size: [20, 15, 8], aspect: 1.6 },
    { size: [80000, 5000, 300], aspect: 0.52 },
    { size: [0.04, 0.02, 0.01], aspect: 1.2 },
  ])("fits the full model to the limiting viewport dimension: $size", ({ size, aspect }) => {
    const ctx = context();
    const camera = ctx.camera;
    camera.fov = 36;
    camera.aspect = aspect;
    camera.up.set(0, 0, 1);
    const bounds = new THREE.Box3(new THREE.Vector3(), new THREE.Vector3(...size));
    frameModel(ctx, bounds, "model");
    for (const preset of ["iso", "front", "back", "left", "right", "top", "bottom"] as const) {
      camera.position.copy(presetPosition(preset, ctx));
      camera.lookAt(ctx.center);
      camera.updateMatrixWorld();
      const points = Array.from({ length: 8 }, (_, corner) => new THREE.Vector3(
        corner & 1 ? size[0] : 0,
        corner & 2 ? size[1] : 0,
        corner & 4 ? size[2] : 0,
      ).project(camera));
      const extent = Math.max(...points.flatMap(({ x, y }) => [Math.abs(x), Math.abs(y)]));
      expect(extent).toBeLessThan(0.9);
      expect(extent).toBeGreaterThan(0.75);
      expect(points.every(({ z }) => z >= -1 && z <= 1)).toBe(true);
      expect(camera.position.distanceTo(ctx.center)).toBeLessThan(ctx.controls.maxDistance);
    }
  });


  it("resets the camera when the same path changes scale or position", () => {
    const ctx = context();
    frameModel(ctx, box(400), "wing");
    expect(frameModel(ctx, box(4000), "wing")).toBe(true);
    expect(frameModel(ctx, box(4000, 9000), "wing")).toBe(true);
  });

  it("waits for the pointer to pause before probing large meshes", () => {
    vi.useFakeTimers();
    const probe = vi.fn();
    const geometry = new THREE.BufferGeometry();
    geometry.setIndex(new THREE.BufferAttribute(new Uint32Array(3), 1));
    const mesh = new THREE.Mesh(geometry);
    const { move, cancel } = createProbeScheduler(probe, () => mesh);
    const event = {} as PointerEvent;
    move(event);
    expect(probe).toHaveBeenCalledTimes(1);
    geometry.setIndex(new THREE.BufferAttribute(new Uint32Array(750_003), 1));
    move(event);
    move(event);
    expect(probe).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(60);
    expect(probe).toHaveBeenCalledTimes(2);
    move(event);
    cancel();
    vi.advanceTimersByTime(60);
    expect(probe).toHaveBeenCalledTimes(2);
  });

  it("disposes a geometry shared by the solid and wire surfaces", () => {
    const geometry = buildBufferGeometry(sheetMesh(1));
    const dispose = vi.fn();
    geometry.addEventListener("dispose", dispose);
    const group = new THREE.Group();
    group.add(new THREE.Mesh(geometry), new THREE.Mesh(geometry));
    disposeGroup(group);
    expect(group.children).toEqual([]);
    expect(dispose).toHaveBeenCalled();
  });
});
