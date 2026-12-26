import * as THREE from "three";
import { RoomEnvironment } from "three/examples/jsm/environments/RoomEnvironment.js";
import { createViewportRig, raycastMesh } from "../../components/cad/three/studio";
import {
  currentDirection, fitDistance, SCENE_VIEWS, viewDirection, type CameraPreset,
} from "../../components/cad/three/views";
import type { ViewportPoint } from "../../components/cad/viewportClicks";
import type { FormatScene, ScenePart } from "../../core/formatPreview";
import type { ThemeSpec } from "../../themes";
import { parseGlb } from "./glbScene";
import { depthRange, farthestFrom, sceneBounds } from "./framing";
import { glbSurface, nativeSurface, type PartSurface, type SceneDisplay, type SurfaceHit } from "./partSurface";
import { NO_PARTS, type PartSet } from "./partVisibility";
import { boxEdges } from "./sceneGeometry";

export interface SceneSource {
  scene: FormatScene | undefined;
  glb: ArrayBuffer | undefined;
}

type Framing = "main" | "all" | readonly number[];

export interface SceneStage {
  parts: ScenePart[];
  /** Draws the scene. The first call frames the main parts. */
  show(display: SceneDisplay): void;
  fit(): void;
  focus(parts: Iterable<number>): void;
  look(preset: CameraPreset): void;
  pick(point: ViewportPoint): SurfaceHit | null;
  dispose(): void;
}

function addNativeLights(stage: THREE.Scene, camera: THREE.Camera, theme: ThemeSpec, upAxis: "y" | "z") {
  const up = upAxis === "z" ? new THREE.Vector3(0, 0, 1) : new THREE.Vector3(0, 1, 0);
  const side = upAxis === "z" ? new THREE.Vector3(2, -3, 0) : new THREE.Vector3(2, 0, 3);
  const oppositeSide = upAxis === "z" ? new THREE.Vector3(-3, 2, 0) : new THREE.Vector3(-3, 0, -2);
  const hemisphere = new THREE.HemisphereLight(
    theme.three.hemiSky, theme.three.hemiGround, theme.three.hemiIntensity * 0.65,
  );
  hemisphere.position.copy(up);
  const key = new THREE.DirectionalLight(0xffffff, theme.three.keyIntensity * 1.1);
  key.position.copy(up.clone().multiplyScalar(4).add(side));
  const fill = new THREE.DirectionalLight(0xdbeafe, theme.three.fillIntensity * 0.6);
  fill.position.copy(up.clone().add(oppositeSide));
  const headlight = new THREE.DirectionalLight(0xffffff, theme.three.keyIntensity * 0.5);
  headlight.position.set(0, 0, 0);
  headlight.target.position.set(0, 0, -1);
  camera.add(headlight, headlight.target);
  stage.add(hemisphere, key, fill, camera);
}

function addMaterialLights(stage: THREE.Scene, renderer: THREE.WebGLRenderer): () => void {
  const room = new RoomEnvironment();
  const generator = new THREE.PMREMGenerator(renderer);
  let environment: THREE.WebGLRenderTarget;
  try { environment = generator.fromScene(room); }
  finally { room.dispose(); generator.dispose(); }
  stage.environment = environment.texture;
  const sun = new THREE.DirectionalLight(0xffffff, 2.2);
  sun.position.set(2, -3, 4);
  stage.add(new THREE.HemisphereLight(0xffffff, 0x515e73, 2), sun);
  return () => environment.dispose();
}

async function loadSurface({ scene, glb }: SceneSource, color: number): Promise<PartSurface> {
  if (glb) return glbSurface(await parseGlb(glb), color);
  if (scene?.geometry) return nativeSurface(scene, color);
  throw new Error("No triangle surface is available.");
}

function radiusOf(box: THREE.Box3): number {
  return box.getBoundingSphere(new THREE.Sphere()).radius || 1;
}

function measure(root: THREE.Object3D): THREE.Box3 {
  const bounds = new THREE.Box3().setFromObject(root, true);
  const sphere = bounds.getBoundingSphere(new THREE.Sphere());
  if (![sphere.radius, ...sphere.center.toArray()].every(Number.isFinite)) {
    throw new Error("The model has invalid world bounds.");
  }
  return bounds;
}

export async function openStage(
  container: HTMLDivElement, source: SceneSource, theme: ThemeSpec, signal: AbortSignal,
): Promise<SceneStage> {
  const cleanup: (() => void)[] = [];
  const dispose = () => { for (const release of cleanup.splice(0).reverse()) release(); };
  try {
    const surface = await loadSurface(source, theme.three.headNeutral);
    cleanup.push(surface.dispose);
    signal.throwIfAborted();
    const upAxis = source.scene?.up_axis ?? (source.glb ? "y" : "z");
    const views = SCENE_VIEWS[upAxis];
    const rig = createViewportRig(container, theme, true, upAxis);
    const { renderer, camera, controls } = rig;
    cleanup.push(() => {
      rig.probeGeom.dispose();
      rig.probeMat.dispose();
      controls.dispose();
      renderer.dispose();
      renderer.domElement.remove();
    });
    controls.enableDamping = false;

    const { root, parts } = surface;
    const stage = new THREE.Scene();
    stage.add(root);
    if (source.glb) cleanup.push(addMaterialLights(stage, renderer));
    else addNativeLights(stage, camera, theme, upAxis);
    const bounds = measure(root);
    const outline = new THREE.LineSegments(
      new THREE.BufferGeometry(), new THREE.LineBasicMaterial({ color: theme.three.probeColor, toneMapped: false }),
    );
    outline.frustumCulled = false;
    stage.add(outline);
    cleanup.push(() => { outline.geometry.dispose(); outline.material.dispose(); });

    let hidden = NO_PARTS;
    let outlined: { hidden: PartSet; selected: PartSet } | undefined;
    let framing: Framing | undefined;
    let visible = bounds;
    let main = bounds;

    const boundsOf = (list: Iterable<number>) => {
      const box = new THREE.Box3();
      for (const part of list) if (!hidden.has(part)) box.union(surface.boxOf(part));
      return box;
    };
    const measureVisible = () => {
      const measured = sceneBounds(surface, hidden);
      visible = measured.visible.isEmpty() ? bounds : measured.visible;
      main = measured.main.isEmpty() ? visible : measured.main;
    };
    const framedBounds = (): THREE.Box3 => {
      if (framing === "all") return visible;
      const chosen = framing && framing !== "main" ? boundsOf(framing) : main;
      return chosen.isEmpty() ? main : chosen;
    };
    const render = () => {
      Object.assign(camera, depthRange(camera.position, controls.target, visible));
      camera.updateProjectionMatrix();
      renderer.render(stage, camera);
    };
    const limitZoom = () => {
      const distance = camera.position.distanceTo(controls.target);
      controls.minDistance = Math.min(radiusOf(framedBounds()), radiusOf(main)) / 100;
      controls.maxDistance = Math.max(farthestFrom(controls.target, visible) * 20, distance * 2);
    };
    const place = (target: THREE.Vector3, back: THREE.Vector3) => {
      const box = framedBounds();
      const distance = fitDistance(camera, box, target, back, radiusOf(box) * 0.04);
      controls.target.copy(target);
      camera.position.copy(target).addScaledVector(back, distance);
      limitZoom();
      controls.update();
      render();
    };
    const lookFrom = (back: THREE.Vector3, next: Framing) => {
      framing = next;
      place(framedBounds().getCenter(new THREE.Vector3()), back);
    };
    const resize = () => {
      const width = Math.max(container.clientWidth, 1);
      const height = Math.max(container.clientHeight, 1);
      renderer.setSize(width, height);
      camera.aspect = width / height;
      camera.updateProjectionMatrix();
      if (framing) place(controls.target.clone(), currentDirection(rig));
    };

    resize();
    controls.addEventListener("change", render);
    const observed = new ResizeObserver(resize);
    observed.observe(container);
    cleanup.push(() => {
      observed.disconnect();
      controls.removeEventListener("change", render);
    });

    return {
      parts,
      show(display) {
        surface.show(display);
        if (!framing || hidden !== display.hidden) {
          ({ hidden } = display);
          measureVisible();
          if (framing) limitZoom();
        }
        if (outlined?.hidden !== hidden || outlined.selected !== display.selected) {
          outlined = { hidden, selected: display.selected };
          const boxes = [...display.selected].filter((part) => !hidden.has(part)).map(surface.boxOf);
          outline.geometry.dispose();
          outline.geometry = new THREE.BufferGeometry()
            .setAttribute("position", new THREE.BufferAttribute(boxEdges(boxes), 3));
        }
        if (framing) render();
        else lookFrom(viewDirection(views, "iso"), "main");
      },
      fit: () => lookFrom(currentDirection(rig), "all"),
      focus(list) {
        const chosen = [...list];
        if (!boundsOf(chosen).isEmpty()) lookFrom(currentDirection(rig), chosen);
      },
      look: (preset) => lookFrom(viewDirection(views, preset), framing ?? "main"),
      pick(point) {
        const hit = raycastMesh(point, renderer.domElement.getBoundingClientRect(), camera, root, true);
        return hit && surface.locate(hit);
      },
      dispose,
    };
  } catch (error) {
    dispose();
    throw error;
  }
}
