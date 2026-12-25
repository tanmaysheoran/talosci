import { useEffect, useRef, useState } from "react";
import * as THREE from "three";
import { RoomEnvironment } from "three/examples/jsm/environments/RoomEnvironment.js";
import { createViewportRig, type ViewportRig } from "../../components/cad/three/studio";
import type { FormatScene, SceneField, ScenePart } from "../../core/formatPreview";
import type { ThemeSpec } from "../../themes";
import { parseGlb } from "./glbScene";
import { fieldColors, fieldRange, partBox, sourceGeometry } from "./sceneGeometry";

export interface SceneDisplay {
  part: number;
  field: SceneField | undefined;
  original: boolean;
  wireframe: boolean;
  isolate: boolean;
}

interface FocusPartHandle {
  current: ((partIndex: number) => void) | null;
}

type WireframeMaterial = THREE.Material & { wireframe: boolean };

function isWireframeMaterial(material: THREE.Material): material is WireframeMaterial {
  return "wireframe" in material && typeof (material as { wireframe?: unknown }).wireframe === "boolean";
}

interface Props {
  scene: FormatScene | undefined;
  glb: ArrayBuffer | undefined;
  theme: ThemeSpec;
  display: SceneDisplay;
  focusPartRef?: FocusPartHandle;
  onParts: (parts: ScenePart[]) => void;
  onSelect: (part: number, face: number | null) => void;
}

function frame(rig: ViewportRig, bounds: THREE.Box3) {
  if (bounds.isEmpty()) return;
  const sphere = bounds.getBoundingSphere(new THREE.Sphere());
  const radius = sphere.radius || 1;
  const { camera, controls } = rig;
  const halfVertical = THREE.MathUtils.degToRad(camera.fov / 2);
  const halfHorizontal = Math.atan(Math.tan(halfVertical) * camera.aspect);
  const distance = 1.2 * radius / Math.sin(Math.min(halfVertical, halfHorizontal));
  const direction = camera.up.z ? new THREE.Vector3(1, -1.4, 1) : new THREE.Vector3(1, 0.8, 1.4);
  camera.position.copy(sphere.center).addScaledVector(direction.normalize(), distance);
  camera.near = Math.max(distance / 100_000, radius / 10_000);
  camera.far = distance * 20;
  camera.updateProjectionMatrix();
  controls.target.copy(sphere.center);
  controls.minDistance = radius / 100;
  controls.maxDistance = distance * 8;
  controls.update();
}

function buildSurface(scene: FormatScene, neutral: THREE.MeshStandardMaterial) {
  const source = scene.geometry!;
  const geometry = sourceGeometry(source);
  const original = neutral.clone();
  original.vertexColors = Boolean(source.vertex_colors);
  if (original.vertexColors) original.color.set(0xffffff);
  const mesh: THREE.Mesh<THREE.BufferGeometry, THREE.Material> = new THREE.Mesh(geometry, original);
  const overlay = new THREE.MeshBasicMaterial({ vertexColors: true, side: THREE.DoubleSide, toneMapped: false });
  let sampled: THREE.BufferGeometry | undefined;
  let currentField: SceneField | undefined;

  return {
    root: mesh,
    display(next: SceneDisplay) {
      original.wireframe = next.wireframe;
      overlay.wireframe = next.wireframe;
      if (!next.field) {
        mesh.geometry = geometry;
        mesh.material = next.original ? original : neutral;
      } else {
        sampled ??= geometry.toNonIndexed();
        if (next.field !== currentField) {
          sampled.dispose();
          sampled.setAttribute("color", fieldColors(source, next.field, fieldRange(next.field)));
          currentField = next.field;
        }
        mesh.geometry = sampled;
        mesh.material = overlay;
      }
      const selected = next.isolate && next.part >= 0 ? scene.objects[next.part] : undefined;
      const start = selected?.triangle_count ? selected.first_triangle * 3 : 0;
      const count = selected?.triangle_count ? selected.triangle_count * 3 : Infinity;
      geometry.setDrawRange(0, Infinity);
      sampled?.setDrawRange(0, Infinity);
      mesh.geometry.setDrawRange(start, count);
    },
    dispose() {
      geometry.dispose();
      sampled?.dispose();
      original.dispose();
      overlay.dispose();
    },
  };
}

export function SceneViewport({ scene, glb, theme, display, focusPartRef, onParts, onSelect }: Props) {
  const mount = useRef<HTMLDivElement>(null);
  const current = useRef({ display, focusPartRef, onParts, onSelect });
  current.current = { display, focusPartRef, onParts, onSelect };
  const rigActions = useRef<{
    change: (next: SceneDisplay) => void;
    fit: () => void;
    focusPart: (partIndex: number) => void;
  } | null>(null);
  const [state, setState] = useState<{ ready?: boolean; error?: string }>({});

  useEffect(() => {
    const container = mount.current;
    if (!container) return;
    const attachedFocusRef = current.current.focusPartRef;
    setState({});
    let active = true;
    let stop: (() => void) | undefined;
    let release: (() => void) | undefined;
    let rig: ViewportRig | undefined;
    let environment: THREE.WebGLRenderTarget | undefined;
    const dispose = () => {
      rigActions.current = null;
      if (attachedFocusRef) attachedFocusRef.current = null;
      stop?.();
      environment?.dispose();
      rig?.probeGeom.dispose();
      rig?.probeMat.dispose();
      rig?.controls.dispose();
      rig?.renderer.dispose();
      rig?.renderer.domElement.remove();
      release?.();
      stop = release = undefined;
      rig = environment = undefined;
    };
    const setup = async () => {
      const neutral = new THREE.MeshStandardMaterial({ color: theme.three.headNeutral, roughness: 0.82, side: THREE.DoubleSide });
      const flatNeutral = neutral.clone();
      flatNeutral.flatShading = true;
      const surface = scene?.geometry && !glb ? buildSurface(scene, neutral) : undefined;
      release = () => { surface?.dispose(); neutral.dispose(); flatNeutral.dispose(); };
      const model = glb ? await parseGlb(glb) : undefined;
      if (!active) {
        model?.dispose();
        return;
      }
      release = () => { surface?.dispose(); neutral.dispose(); flatNeutral.dispose(); model?.dispose(); };
      const root = model?.root ?? surface?.root;
      if (!root) throw new Error("No triangle surface is available.");
      const parts = model?.parts.map(({ description }) => description) ?? scene!.objects;
      const upAxis = scene?.up_axis ?? (model ? "y" : "z");
      const local = createViewportRig(container, theme, true, upAxis);
      const initialWireframe = new Map<THREE.Material, boolean>();
      model?.parts.forEach(({ source }) => {
        const list = Array.isArray(source) ? source : [source];
        for (const material of list) {
          if (isWireframeMaterial(material) && !initialWireframe.has(material)) {
            initialWireframe.set(material, material.wireframe);
          }
        }
      });
      rig = local;
      const { renderer, camera, controls } = local;
      controls.enableDamping = false;
      if (model) {
        const room = new RoomEnvironment();
        const pmrem = new THREE.PMREMGenerator(renderer);
        try { environment = pmrem.fromScene(room); }
        finally { room.dispose(); pmrem.dispose(); }
      }

      const stage = new THREE.Scene();
      stage.environment = environment?.texture ?? null;
      stage.add(root, new THREE.HemisphereLight(0xffffff, 0x515e73, 2));
      const sun = new THREE.DirectionalLight(0xffffff, 2.2);
      sun.position.set(2, -3, 4);
      stage.add(sun);
      const selection = new THREE.Box3Helper(new THREE.Box3(), theme.three.probeColor);
      selection.visible = false;
      stage.add(selection);
      const bounds = new THREE.Box3().setFromObject(root, true);
      const sphere = bounds.getBoundingSphere(new THREE.Sphere());
      if (!Number.isFinite(sphere.radius) || !sphere.center.toArray().every(Number.isFinite)) {
        selection.geometry.dispose();
        (selection.material as THREE.Material).dispose();
        throw new Error("The model has invalid world bounds.");
      }
      const render = () => renderer.render(stage, camera);
      const targetBox = (partIndex: number) => {
        const entry = model?.parts[partIndex];
        if (entry) return new THREE.Box3().setFromObject(entry.object, true);
        return scene ? partBox(scene, partIndex) : new THREE.Box3();
      };
      const change = (next: SceneDisplay) => {
        neutral.wireframe = next.wireframe;
        flatNeutral.wireframe = next.wireframe;
        surface?.display(next);
        model?.parts.forEach(({ object, source }, index) => {
          const list = Array.isArray(source) ? source : [source];
          for (const material of list) {
            const base = initialWireframe.get(material);
            if (base !== undefined && isWireframeMaterial(material)) material.wireframe = next.wireframe || base;
          }
          object.material = next.original ? source : object.geometry.hasAttribute("normal") ? neutral : flatNeutral;
          object.visible = !next.isolate || next.part < 0 || index === next.part;
        });
        const box = targetBox(next.part);
        selection.visible = !box.isEmpty();
        selection.box.copy(box);
        render();
      };
      const fit = () => { frame(local, bounds); render(); };
      const focusPart = (partIndex: number) => {
        const box = targetBox(partIndex);
        if (box.isEmpty()) return;
        frame(local, box);
        render();
      };
      const resize = () => {
        const width = Math.max(container.clientWidth, 1);
        const height = Math.max(container.clientHeight, 1);
        renderer.setSize(width, height);
        camera.aspect = width / height;
        camera.updateProjectionMatrix();
        render();
      };

      const ray = new THREE.Raycaster();
      const pointer = new THREE.Vector2();
      const canvas = renderer.domElement;
      let down: [number, number] | undefined;
      const start = (event: PointerEvent) => { down = [event.clientX, event.clientY]; };
      const pick = (event: PointerEvent) => {
        const origin = down;
        down = undefined;
        if (event.button !== 0 || !origin || Math.hypot(event.clientX - origin[0], event.clientY - origin[1]) > 5) return;
        const rect = canvas.getBoundingClientRect();
        pointer.set((event.clientX - rect.left) / rect.width * 2 - 1, 1 - (event.clientY - rect.top) / rect.height * 2);
        ray.setFromCamera(pointer, camera);
        const hit = ray.intersectObject(root, true).find((item) => item.object.visible);
        if (!hit) return;
        if (model) {
          current.current.onSelect(model.parts.findIndex(({ object }) => object === hit.object), null);
        } else if (hit.faceIndex != null) {
          const face = hit.faceIndex;
          const part = parts.findIndex((item) => face >= item.first_triangle && face < item.first_triangle + item.triangle_count);
          current.current.onSelect(part, face);
        }
      };
      const observed = new ResizeObserver(resize);
      stop = () => {
        observed.disconnect();
        controls.removeEventListener("change", render);
        canvas.removeEventListener("pointerdown", start);
        canvas.removeEventListener("pointerup", pick);
        selection.geometry.dispose();
        (selection.material as THREE.Material).dispose();
      };
      canvas.addEventListener("pointerdown", start);
      canvas.addEventListener("pointerup", pick);
      controls.addEventListener("change", render);
      observed.observe(container);
      resize();
      fit();
      change(current.current.display);
      rigActions.current = { change, fit, focusPart };
      if (attachedFocusRef) attachedFocusRef.current = focusPart;
      current.current.onParts(parts);
      setState({ ready: true });
    };
    void setup().catch((error: unknown) => {
      if (!active) return;
      dispose();
      setState({ error: error instanceof Error ? error.message : String(error) });
    });
    return () => {
      active = false;
      dispose();
    };
  }, [scene, glb, theme]);

  useEffect(() => { rigActions.current?.change(display); }, [display]);
  return <div className="engineering-stage">
    <div className="engineering-canvas" aria-label="Engineering model" ref={mount} tabIndex={0}
      onKeyDown={(event) => {
        if (event.key.toLowerCase() === "f") {
          event.preventDefault();
          rigActions.current?.fit();
        }
      }} />
    {state.error && <p className="file-content" role="alert">{state.error}</p>}
    {!state.ready && !state.error && <p className="file-content" role="status">Preparing the 3D view…</p>}
    {state.ready && <button type="button" className="btn btn-sm" onClick={() => rigActions.current?.fit()}>Fit model</button>}
  </div>;
}
