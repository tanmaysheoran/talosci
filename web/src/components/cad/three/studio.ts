import type React from "react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import type { ThemeSpec } from "../../../themes";

export type CameraPreset = "iso" | "front" | "side" | "top" | "rear";

export interface CameraAnimTarget {
  startPos: THREE.Vector3;
  endPos: THREE.Vector3;
  startTarget: THREE.Vector3;
  endTarget: THREE.Vector3;
  startTime: number;
  duration: number;
}

export interface CameraRigContext {
  camera: THREE.PerspectiveCamera;
  controls: OrbitControls;
  animTarget: CameraAnimTarget | null;
}

export interface ViewportRig {
  renderer: THREE.WebGLRenderer;
  camera: THREE.PerspectiveCamera;
  controls: OrbitControls;
  probeGeom: THREE.SphereGeometry;
  probeMat: THREE.MeshBasicMaterial;
  probeMarker: THREE.Mesh;
}

export function createViewportRig(
  container: HTMLDivElement,
  theme: ThemeSpec,
  autoClear = true,
  upAxis: "y" | "z" = "z",
): ViewportRig {
  const renderer = new THREE.WebGLRenderer({
    antialias: true,
    alpha: false,
    powerPreference: "high-performance",
  });
  renderer.autoClear = autoClear;
  renderer.setClearColor(theme.three.clearHex, 1);
  renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
  renderer.setSize(container.clientWidth || 760, container.clientHeight || 560);
  renderer.toneMapping = THREE.ACESFilmicToneMapping;
  renderer.toneMappingExposure = 1.15;
  renderer.domElement.style.display = "block";
  container.innerHTML = "";
  container.appendChild(renderer.domElement);

  const camera = new THREE.PerspectiveCamera(
    36,
    (container.clientWidth || 760) / Math.max(container.clientHeight || 560, 1),
    1,
    20000,
  );
  camera.up.set(0, upAxis === "y" ? 1 : 0, upAxis === "z" ? 1 : 0);
  camera.position.set(600, -800, 450);

  const controls = new OrbitControls(camera, renderer.domElement);
  controls.enableDamping = true;
  controls.dampingFactor = 0.085;
  controls.rotateSpeed = 0.85;
  controls.panSpeed = 0.85;
  controls.zoomSpeed = 1.1;
  controls.maxDistance = 8000;
  controls.minDistance = 40;

  const probeGeom = new THREE.SphereGeometry(4.5, 16, 16);
  const probeMat = new THREE.MeshBasicMaterial({ color: theme.three.probeColor });
  const probeMarker = new THREE.Mesh(probeGeom, probeMat);
  probeMarker.visible = false;

  return { renderer, camera, controls, probeGeom, probeMat, probeMarker };
}

export function stepCameraAnim(ctx: CameraRigContext, now: number): void {
  if (!ctx.animTarget) return;
  const elapsed = now - ctx.animTarget.startTime;
  const u = Math.min(1, elapsed / ctx.animTarget.duration);
  const ease = 1 - Math.pow(1 - u, 3);
  ctx.camera.position.lerpVectors(ctx.animTarget.startPos, ctx.animTarget.endPos, ease);
  ctx.controls.target.lerpVectors(ctx.animTarget.startTarget, ctx.animTarget.endTarget, ease);
  if (u >= 1) ctx.animTarget = null;
}

export function animateCameraTo(
  ctx: CameraRigContext,
  endPos: THREE.Vector3,
  endTarget: THREE.Vector3,
): void {
  if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
    ctx.animTarget = null;
    ctx.camera.position.copy(endPos);
    ctx.controls.target.copy(endTarget);
    ctx.controls.update();
    return;
  }
  ctx.animTarget = {
    startPos: ctx.camera.position.clone(),
    endPos,
    startTarget: ctx.controls.target.clone(),
    endTarget,
    startTime: performance.now(),
    duration: 280,
  };
}

export function raycastMesh(
  ev: { clientX: number; clientY: number },
  domElement: HTMLCanvasElement,
  camera: THREE.Camera,
  raycaster: THREE.Raycaster,
  pointer: THREE.Vector2,
  target: THREE.Object3D,
): THREE.Intersection | null {
  const rect = domElement.getBoundingClientRect();
  pointer.x = ((ev.clientX - rect.left) / rect.width) * 2 - 1;
  pointer.y = -((ev.clientY - rect.top) / rect.height) * 2 + 1;
  raycaster.setFromCamera(pointer, camera);
  const hits = raycaster.intersectObject(target, false);
  return hits.length > 0 ? hits[0] : null;
}

const IMMEDIATE_PROBE_INDICES = 750_000;

/** Probe small meshes on every pointer move. Wait for the pointer to pause on meshes that are slow to raycast. */
export function createProbeScheduler(probe: (event: PointerEvent) => void, target: () => THREE.Mesh | null) {
  let timer: ReturnType<typeof setTimeout> | undefined;
  const cancel = () => clearTimeout(timer);
  const move = (event: PointerEvent) => {
    cancel();
    if ((target()?.geometry.index?.count ?? 0) <= IMMEDIATE_PROBE_INDICES) probe(event);
    else timer = setTimeout(() => probe(event), 60);
  };
  return { move, cancel };
}

export function faceAverage(values: Float32Array | null, face: THREE.Face | null | undefined): number | null {
  if (!values || !face || values.length <= face.c) return null;
  const mean = (values[face.a] + values[face.b] + values[face.c]) / 3;
  return Number.isFinite(mean) ? mean : null;
}

export function createBoxWireframe(
  box: { x: [number, number]; y: [number, number]; z: [number, number] },
  color: number,
  opacity: number,
  minSize = 0,
): THREE.LineSegments {
  const sx = Math.max(box.x[1] - box.x[0], minSize);
  const sy = Math.max(box.y[1] - box.y[0], minSize);
  const sz = Math.max(box.z[1] - box.z[0], minSize);
  const boxGeo = new THREE.BoxGeometry(sx, sy, sz);
  const edges = new THREE.EdgesGeometry(boxGeo);
  boxGeo.dispose();
  const mat = new THREE.LineBasicMaterial({ color, transparent: true, opacity });
  const lines = new THREE.LineSegments(edges, mat);
  lines.position.set(
    0.5 * (box.x[0] + box.x[1]),
    0.5 * (box.y[0] + box.y[1]),
    0.5 * (box.z[0] + box.z[1]),
  );
  return lines;
}

export function handleViewportKey(
  event: React.KeyboardEvent<HTMLDivElement>,
  handlers: {
    movePreset: (preset: CameraPreset) => void;
    toggleWire: () => void;
    toggleGrid: () => void;
    toggleLegality?: () => void;
  },
): void {
  if (event.metaKey || event.ctrlKey || event.altKey) return;
  const key = event.key.toLowerCase();
  if (key === "1" || key === "r") handlers.movePreset("iso");
  else if (key === "2") handlers.movePreset("front");
  else if (key === "3") handlers.movePreset("side");
  else if (key === "4") handlers.movePreset("top");
  else if (key === "5") handlers.movePreset("rear");
  else if (key === "w") handlers.toggleWire();
  else if (key === "l" && handlers.toggleLegality) handlers.toggleLegality();
  else if (key === "g") handlers.toggleGrid();
}

export interface StudioLights {
  hemi: THREE.HemisphereLight;
  keyLight: THREE.DirectionalLight;
  fillLight: THREE.DirectionalLight;
  underBounce: THREE.DirectionalLight;
}

export function addStudioLights(scene: THREE.Scene, theme: ThemeSpec): StudioLights {
  const hemi = new THREE.HemisphereLight(
    theme.three.hemiSky,
    theme.three.hemiGround,
    theme.three.hemiIntensity,
  );
  hemi.position.set(0, 0, 2200);
  scene.add(hemi);

  const keyLight = new THREE.DirectionalLight(0xffffff, theme.three.keyIntensity);
  keyLight.position.set(1000, -1200, 1600);
  scene.add(keyLight);

  const fillLight = new THREE.DirectionalLight(0xe4e4e7, theme.three.fillIntensity);
  fillLight.position.set(-1100, 900, 800);
  scene.add(fillLight);

  const underBounce = new THREE.DirectionalLight(0xa1a1aa, 0.42);
  underBounce.position.set(200, 200, -1000);
  scene.add(underBounce);

  return { hemi, keyLight, fillLight, underBounce };
}

export function updateStudioLights(lights: StudioLights, theme: ThemeSpec): void {
  lights.hemi.color.setHex(theme.three.hemiSky);
  lights.hemi.groundColor.setHex(theme.three.hemiGround);
  lights.hemi.intensity = theme.three.hemiIntensity;
  lights.keyLight.intensity = theme.three.keyIntensity;
  lights.fillLight.intensity = theme.three.fillIntensity;
}

const DIRECTIONS: Record<CameraPreset, [number, number, number]> = {
  iso: [0.7, -0.84, 0.4],
  front: [-1.15, 0, 0.06],
  rear: [1.15, 0, 0.06],
  side: [0, -1.18, 0.04],
  top: [0, -0.0001, 1],
};

export function presetPosition(
  preset: CameraPreset,
  ctx: FramedContext,
  box = ctx.modelBounds,
): THREE.Vector3 {
  const { camera, center, radius } = ctx;
  const back = new THREE.Vector3(...DIRECTIONS[preset]).normalize();
  const right = new THREE.Vector3().crossVectors(camera.up, back).normalize();
  const up = new THREE.Vector3().crossVectors(back, right);
  const halfHeight = Math.tan(THREE.MathUtils.degToRad(camera.getEffectiveFOV()) / 2);
  const halfWidth = halfHeight * camera.aspect;
  if (!box || box.isEmpty()) return center.clone().addScaledVector(back, 4 * radius);
  const target = box.getCenter(new THREE.Vector3());
  const offset = new THREE.Vector3();
  let distance = 2 * camera.near;
  for (const x of [box.min.x, box.max.x]) {
    for (const y of [box.min.y, box.max.y]) {
      for (const z of [box.min.z, box.max.z]) {
        offset.set(x, y, z).sub(target);
        const vertical = Math.abs(offset.dot(up)) / halfHeight;
        const horizontal = Math.abs(offset.dot(right)) / halfWidth;
        const depth = offset.dot(back);
        distance = Math.max(distance, depth + Math.max(2 * camera.near, 1.18 * vertical, 1.18 * horizontal));
      }
    }
  }
  return target.addScaledVector(back, distance);
}


export function createStudioGrid(
  center: THREE.Vector3,
  radius: number,
  minZ: number,
  theme: ThemeSpec,
): THREE.GridHelper {
  const gridSize = Math.ceil((radius * 3.6) / 100) * 100;
  const grid = new THREE.GridHelper(
    gridSize,
    28,
    theme.three.gridCenter,
    theme.three.gridLines,
  );
  grid.rotation.x = Math.PI / 2;
  grid.position.set(center.x, center.y, minZ - 28);
  return grid;
}

export interface FramedContext extends CameraRigContext {
  center: THREE.Vector3;
  radius: number;
  minZ: number;
  framedKey: string | null;
  modelBounds?: THREE.Box3;
}

/**
 * Record new model bounds and move the camera to the default view. The current view is kept when `viewKey` matches
 * the framed model and its size and position are similar. Returns whether the camera moved.
 */
export function frameModel(ctx: FramedContext, box: THREE.Box3, viewKey?: string): boolean {
  const center = box.getCenter(new THREE.Vector3());
  const radius = box.getSize(new THREE.Vector3()).length() * 0.5 || 1;
  ctx.modelBounds = box.clone();
  const keep = viewKey !== undefined
    && ctx.framedKey === viewKey
    && radius < ctx.radius * 2
    && radius > ctx.radius / 2
    && center.distanceTo(ctx.center) < ctx.radius;
  ctx.center = center;
  ctx.radius = radius;
  ctx.minZ = box.min.z;
  ctx.framedKey = viewKey ?? null;
  if (keep) return false;
  ctx.animTarget = null;
  ctx.controls.minDistance = radius * 0.01;
  ctx.controls.maxDistance = radius * 100;
  ctx.camera.near = radius * 0.001;
  ctx.camera.far = radius * 120;
  ctx.camera.updateProjectionMatrix();
  ctx.camera.position.copy(presetPosition("iso", ctx));
  ctx.controls.target.copy(center);
  ctx.controls.update();
  return true;
}

export function disposeGroup(group: THREE.Group): void {
  while (group.children.length > 0) {
    const child = group.children[0];
    group.remove(child);
    child.traverse((obj) => {
      if ("geometry" in obj && obj.geometry instanceof THREE.BufferGeometry) {
        obj.geometry.dispose();
      }
      if ("material" in obj && obj.material) {
        const mats = Array.isArray(obj.material) ? obj.material : [obj.material];
        for (const m of mats) {
          if (m instanceof THREE.Material) m.dispose();
        }
      }
    });
  }
}
