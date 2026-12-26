import * as THREE from "three";
import { describe, expect, it, vi } from "vitest";
import { applyPaneAspect, comparisonPaneAspect, frameComparison, type ComparisonCamera } from "./comparison";
import { presetPosition } from "./views";

const FULL = comparisonPaneAspect(1200, 600, false);
const SPLIT = comparisonPaneAspect(1200, 600, true);
const PRESETS = ["iso", "front", "back", "left", "right", "top", "bottom"] as const;

function context(): ComparisonCamera {
  const camera = new THREE.PerspectiveCamera(36, FULL);
  camera.up.set(0, 0, 1);
  return {
    camera,
    controls: { target: new THREE.Vector3(), update: vi.fn() } as unknown as ComparisonCamera["controls"],
    animTarget: null, center: new THREE.Vector3(), radius: 1, minZ: 0, framedKey: null, presetView: null,
  };
}

const bounds = (x: number, y: number, z: number) => new THREE.Box3(new THREE.Vector3(), new THREE.Vector3(x, y, z));

function extent({ camera, controls }: ComparisonCamera, { min, max }: THREE.Box3): number {
  camera.lookAt(controls.target);
  camera.updateMatrixWorld();
  return Math.max(...Array.from({ length: 8 }, (_, corner) => {
    const point = new THREE.Vector3(
      corner & 1 ? max.x : min.x,
      corner & 2 ? max.y : min.y,
      corner & 4 ? max.z : min.z,
    ).project(camera);
    return Math.max(Math.abs(point.x), Math.abs(point.y));
  }));
}

function expectPreset(ctx: ComparisonCamera, preset: (typeof PRESETS)[number]) {
  expect(ctx.camera.position.distanceTo(presetPosition(preset, ctx))).toBeLessThan(1e-6);
  expect(ctx.controls.target.distanceTo(ctx.center)).toBeLessThan(1e-6);
}

describe("comparison framing", () => {
  it("measures one pane only when the canvas is split", () => {
    expect(comparisonPaneAspect(801, 400, false)).toBe(801 / 400);
    expect(comparisonPaneAspect(801, 400, true)).toBe(1);
    expect(comparisonPaneAspect(0, 0, true)).toBe(1);
  });

  it.each([bounds(400, 400, 0), bounds(1800, 200, 60)])("opens a wide model inside each side pane", (box) => {
    const ctx = context();
    expect(frameComparison(ctx, box, SPLIT, "wing")).toBe(true);
    expect(ctx.camera.aspect).toBe(SPLIT);
    expect(extent(ctx, box)).toBeLessThan(1);

    const fullWidth = context();
    frameComparison(fullWidth, box, FULL, "wing");
    fullWidth.camera.aspect = SPLIT;
    fullWidth.camera.updateProjectionMatrix();
    expect(extent(fullWidth, box)).toBeGreaterThan(1);
  });

  it.each(PRESETS)("refits an unmoved %s view when the pane changes", (preset) => {
    const ctx = context();
    const box = bounds(1800, 900, 60);
    frameComparison(ctx, box, FULL, "wing");
    ctx.camera.position.copy(presetPosition(preset, ctx));
    for (const aspect of [SPLIT, FULL, SPLIT]) {
      applyPaneAspect(ctx, aspect);
      expect(ctx.camera.aspect).toBe(aspect);
      expectPreset(ctx, preset);
      expect(extent(ctx, box)).toBeLessThan(1);
    }
  });

  it("keeps an orbit through refinement and pane changes", () => {
    const ctx = context();
    frameComparison(ctx, bounds(400, 400, 0), SPLIT, "wing");
    ctx.camera.position.set(900, -200, 300);
    ctx.controls.target.set(180, 210, 5);
    expect(frameComparison(ctx, bounds(402, 400, 0), SPLIT, "wing")).toBe(false);
    applyPaneAspect(ctx, FULL);
    expect(frameComparison(ctx, bounds(404, 400, 0), SPLIT, "wing")).toBe(false);
    expect(ctx.camera.aspect).toBe(SPLIT);
    expect(ctx.camera.position.toArray()).toEqual([900, -200, 300]);
    expect(ctx.controls.target.toArray()).toEqual([180, 210, 5]);
  });

  it("holds a preset still during refinement and fits the refined bounds on the next pane change", () => {
    const ctx = context();
    const refined = bounds(400, 400, 0);
    frameComparison(ctx, bounds(400, 320, 0), FULL, "wing");
    const opened = ctx.camera.position.clone();
    expect(frameComparison(ctx, refined, FULL, "wing")).toBe(false);
    expect(ctx.camera.position.equals(opened)).toBe(true);
    applyPaneAspect(ctx, SPLIT);
    expectPreset(ctx, "iso");
    expect(extent(ctx, refined)).toBeLessThan(1);
  });

  it("refits an unmoved view when the second model arrives and splits the canvas", () => {
    const ctx = context();
    const both = bounds(1800, 400, 0);
    frameComparison(ctx, bounds(1700, 400, 0), FULL, "wing");
    expect(frameComparison(ctx, both, SPLIT, "wing")).toBe(false);
    expectPreset(ctx, "iso");
    expect(extent(ctx, both)).toBeLessThan(1);
  });

  it("redirects a preset animation without jumping", () => {
    const ctx = context();
    frameComparison(ctx, bounds(1800, 900, 60), FULL, "wing");
    const start = ctx.camera.position.clone();
    ctx.animTarget = {
      startPos: start.clone(), endPos: presetPosition("front", ctx),
      startTarget: ctx.center.clone(), endTarget: ctx.center.clone(), startTime: 0, duration: 280,
    };
    applyPaneAspect(ctx, SPLIT);
    expect(ctx.camera.position.equals(start)).toBe(true);
    expect(ctx.animTarget.endPos.distanceTo(presetPosition("front", ctx))).toBeLessThan(1e-6);
  });
});
