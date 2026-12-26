import type * as THREE from "three";
import type { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import type { ModelCompareMode } from "../ModelCompareViewport";
import { frameModel, type FramedContext, type PaneRect, type StudioLights } from "./studio";
import { presetPosition, type CameraPreset } from "./views";

export interface ProbeInfo {
  x: number;
  y: number;
  z: number;
  devMm: number | null;
}

interface AnimTarget {
  startPos: THREE.Vector3;
  endPos: THREE.Vector3;
  startTarget: THREE.Vector3;
  endTarget: THREE.Vector3;
  startTime: number;
  duration: number;
}

interface PresetView {
  preset: CameraPreset;
  position: THREE.Vector3;
  target: THREE.Vector3;
}

export interface CompareSceneCtx {
  renderer: THREE.WebGLRenderer;
  camera: THREE.PerspectiveCamera;
  controls: OrbitControls;
  baseScene: THREE.Scene;
  headScene: THREE.Scene;
  baseLights: StudioLights;
  headLights: StudioLights;
  baseGroup: THREE.Group;
  headGroup: THREE.Group;
  baseSolid: THREE.Mesh | null;
  baseWire: THREE.Mesh | null;
  baseGrid: THREE.GridHelper | null;
  headSolid: THREE.Mesh | null;
  headWire: THREE.Mesh | null;
  baseGhostWire: THREE.Mesh | null;
  headGrid: THREE.GridHelper | null;
  probeMarker: THREE.Mesh;
  headVertexDevs: Float32Array | null;
  headHeatColors: THREE.BufferAttribute | null;
  headSourceColors: THREE.BufferAttribute | null;
  baseSourceColors: THREE.BufferAttribute | null;
  framedKey: string | null;
  center: THREE.Vector3;
  radius: number;
  minZ: number;
  animTarget: AnimTarget | null;
  presetView: PresetView | null;
  paneAspect: () => number;
}

export type ComparisonCamera = FramedContext & Pick<CompareSceneCtx, "presetView">;

const PRESETS: CameraPreset[] = ["iso", "front", "back", "left", "right", "top", "bottom"];
const VIEW_TOLERANCE = 0.01;

export function comparisonPaneAspect(width: number, height: number, split: boolean): number {
  return Math.max(split ? Math.floor(width / 2) : width, 1) / Math.max(height, 1);
}

export interface ComparisonLayout {
  mode: ModelCompareMode;
  hasBase: boolean;
  hasHead: boolean;
  swipe: number;
  onion: number;
}

export function comparisonPane(
  x: number, rect: PaneRect, { mode, hasBase, hasHead, swipe, onion }: ComparisonLayout,
): { model: "base" | "head"; rect: PaneRect } {
  if (!hasBase || !hasHead) return { model: hasHead ? "head" : "base", rect };
  const { left, top, width, height } = rect;
  if (mode === "side") {
    const half = Math.floor(width / 2);
    return x < left + half
      ? { model: "base", rect: { left, top, width: half, height } }
      : { model: "head", rect: { left: left + half, top, width: width - half, height } };
  }
  const showsBase = mode === "swipe" ? x < left + swipe * width : mode === "onion" && onion < 0.5;
  return { model: showsBase ? "base" : "head", rect };
}

function destination({ animTarget, camera, controls }: ComparisonCamera) {
  return animTarget
    ? { position: animTarget.endPos, target: animTarget.endTarget }
    : { position: camera.position, target: controls.target };
}

function currentPreset(ctx: ComparisonCamera): CameraPreset | null {
  if (!ctx.modelBounds) return null;
  const { position, target } = destination(ctx);
  const tolerance = VIEW_TOLERANCE * position.distanceTo(target);
  const matches = (eye: THREE.Vector3, center: THREE.Vector3) =>
    position.distanceTo(eye) <= tolerance && target.distanceTo(center) <= tolerance;
  const { presetView } = ctx;
  if (presetView && matches(presetView.position, presetView.target)) return presetView.preset;
  return PRESETS.find((preset) => matches(presetPosition(preset, ctx), ctx.center)) ?? null;
}

function rememberPreset(ctx: ComparisonCamera, preset: CameraPreset | null) {
  const { position, target } = destination(ctx);
  ctx.presetView = preset && { preset, position: position.clone(), target: target.clone() };
}

function fitPreset(ctx: ComparisonCamera, preset: CameraPreset) {
  const { position, target } = destination(ctx);
  position.copy(presetPosition(preset, ctx));
  target.copy(ctx.center);
  if (!ctx.animTarget) ctx.controls.update();
  rememberPreset(ctx, preset);
}

function setAspect({ camera }: ComparisonCamera, aspect: number): boolean {
  if (camera.aspect === aspect) return false;
  camera.aspect = aspect;
  camera.updateProjectionMatrix();
  return true;
}

export function applyPaneAspect(ctx: ComparisonCamera, aspect: number): void {
  if (ctx.camera.aspect === aspect) return;
  const preset = currentPreset(ctx);
  setAspect(ctx, aspect);
  if (preset) fitPreset(ctx, preset);
}

export function frameComparison(ctx: ComparisonCamera, box: THREE.Box3, aspect: number, viewKey?: string): boolean {
  const preset = currentPreset(ctx);
  const resized = setAspect(ctx, aspect);
  const moved = frameModel(ctx, box, viewKey);
  if (!moved && preset && resized) fitPreset(ctx, preset);
  else rememberPreset(ctx, moved ? "iso" : preset);
  return moved;
}
