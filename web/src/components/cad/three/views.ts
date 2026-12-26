import * as THREE from "three";
import type { FramedContext } from "./studio";

export type CameraPreset = "iso" | "front" | "back" | "left" | "right" | "top" | "bottom";
export type ViewDirections = Record<CameraPreset, readonly [number, number, number]>;

const POLE_OFFSET = 1e-4;
const FIT_MARGIN = 1.18;

const Z_UP_POLES = { top: [0, -POLE_OFFSET, 1], bottom: [0, -POLE_OFFSET, -1] } as const;

export const MODEL_VIEWS: ViewDirections = {
  iso: [0.7, -0.84, 0.4],
  front: [-1, 0, 0],
  back: [1, 0, 0],
  left: [0, 1, 0],
  right: [0, -1, 0],
  ...Z_UP_POLES,
};

export const SCENE_VIEWS: Record<"y" | "z", ViewDirections> = {
  y: {
    iso: [1, 0.8, 1.4],
    front: [0, 0, 1],
    back: [0, 0, -1],
    left: [-1, 0, 0],
    right: [1, 0, 0],
    top: [0, 1, POLE_OFFSET],
    bottom: [0, -1, POLE_OFFSET],
  },
  z: {
    iso: [1, -1.4, 1],
    front: [0, -1, 0],
    back: [0, 1, 0],
    left: [-1, 0, 0],
    right: [1, 0, 0],
    ...Z_UP_POLES,
  },
};

export function viewDirection(views: ViewDirections, preset: CameraPreset): THREE.Vector3 {
  return new THREE.Vector3(...views[preset]).normalize();
}

export function fitDistance(
  camera: THREE.PerspectiveCamera,
  box: THREE.Box3,
  target: THREE.Vector3,
  back: THREE.Vector3,
  clearance: number,
): number {
  const right = new THREE.Vector3().crossVectors(camera.up, back).normalize();
  const up = new THREE.Vector3().crossVectors(back, right);
  const halfHeight = Math.tan(THREE.MathUtils.degToRad(camera.getEffectiveFOV()) / 2);
  const halfWidth = halfHeight * camera.aspect;
  const offset = new THREE.Vector3();
  let distance = clearance;
  for (const x of [box.min.x, box.max.x]) {
    for (const y of [box.min.y, box.max.y]) {
      for (const z of [box.min.z, box.max.z]) {
        offset.set(x, y, z).sub(target);
        const reach = Math.max(Math.abs(offset.dot(up)) / halfHeight, Math.abs(offset.dot(right)) / halfWidth);
        distance = Math.max(distance, offset.dot(back) + Math.max(clearance, FIT_MARGIN * reach));
      }
    }
  }
  return distance;
}

export function fittedPosition(back: THREE.Vector3, ctx: FramedContext, box = ctx.modelBounds): THREE.Vector3 {
  if (!box || box.isEmpty()) return ctx.center.clone().addScaledVector(back, 4 * ctx.radius);
  const target = box.getCenter(new THREE.Vector3());
  const distance = fitDistance(ctx.camera, box, target, back, 2 * ctx.camera.near);
  return target.addScaledVector(back, distance);
}

export function presetPosition(preset: CameraPreset, ctx: FramedContext, box = ctx.modelBounds): THREE.Vector3 {
  return fittedPosition(viewDirection(MODEL_VIEWS, preset), ctx, box);
}

export function currentDirection({ camera, controls }: Pick<FramedContext, "camera" | "controls">): THREE.Vector3 {
  return camera.position.clone().sub(controls.target).normalize();
}
