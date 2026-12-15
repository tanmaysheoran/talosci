import React, { useCallback, useEffect, useRef, useState } from "react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import type { ThemeSpec } from "../../themes";
import type { MeshGeomDiff, PreviewMeshData } from "../../types";
import { buildBufferGeometry } from "./three/meshGeometry";
import {
  addStudioLights,
  createStudioGrid,
  disposeGroup,
  presetPosition,
  updateStudioLights,
  type CameraPreset,
  type StudioLights,
} from "./three/studio";
import "./ModelCompareViewport.css";

export type ModelCompareMode = "side" | "swipe" | "onion" | "diff";

export interface ModelCompareViewportProps {
  baseMesh: PreviewMeshData | null;
  headMesh: PreviewMeshData | null;
  meshDiff: MeshGeomDiff | null;
  meshPath?: string;
  mode: ModelCompareMode;
  onModeChange: (mode: ModelCompareMode) => void;
  baseLabel: string;
  headLabel: string;
  loading: boolean;
  theme: ThemeSpec;
}

interface ProbeInfo {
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

interface CompareSceneCtx {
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
  center: THREE.Vector3;
  radius: number;
  minZ: number;
  animTarget: AnimTarget | null;
}

const PRESETS: Array<{ id: CameraPreset; label: string; keyHint: string }> = [
  { id: "iso", label: "Iso", keyHint: "1" },
  { id: "front", label: "Front", keyHint: "2" },
  { id: "side", label: "Side", keyHint: "3" },
  { id: "top", label: "Top", keyHint: "4" },
  { id: "rear", label: "Rear", keyHint: "5" },
];

const MODES: Array<{ id: ModelCompareMode; label: string }> = [
  { id: "side", label: "Side by side" },
  { id: "swipe", label: "Swipe" },
  { id: "onion", label: "Onion skin" },
  { id: "diff", label: "Difference" },
];

const BASE_AMBER = 0xd97706;

export const ModelCompareViewport: React.FC<ModelCompareViewportProps> = ({
  baseMesh,
  headMesh,
  meshDiff,
  meshPath,
  mode,
  onModeChange,
  baseLabel,
  headLabel,
  loading,
  theme,
}) => {
  const mountRef = useRef<HTMLDivElement | null>(null);
  const hudRef = useRef<HTMLDivElement | null>(null);
  const ctxRef = useRef<CompareSceneCtx | null>(null);

  const [activePreset, setActivePreset] = useState<CameraPreset>("iso");
  const [showWire, setShowWire] = useState(false);
  const [showGrid, setShowGrid] = useState(true);
  const [swipe, setSwipe] = useState(0.5);
  const [onion, setOnion] = useState(50);
  const [probe, setProbe] = useState<ProbeInfo | null>(null);
  const [webglError, setWebglError] = useState<string | null>(null);

  const hasBase = baseMesh !== null;
  const hasHead = headMesh !== null;
  const hasAny = hasBase || hasHead;
  const hasBoth = hasBase && hasHead;
  const diffDisabled =
    !hasBoth || !meshDiff || meshDiff.geometry_identical;
  const effectiveMode: ModelCompareMode =
    !hasBoth
      ? "side"
      : mode === "diff" && diffDisabled
        ? "side"
        : mode;

  const canZoomToChange = Boolean(
    meshDiff &&
      !meshDiff.geometry_identical &&
      meshDiff.change_bbox_min &&
      meshDiff.change_bbox_max,
  );

  // Refs read by the rAF render loop
  const modeRef = useRef<ModelCompareMode>(effectiveMode);
  const hasBothRef = useRef(hasBoth);
  const hasHeadRef = useRef(hasHead);
  const swipeRef = useRef(swipe);
  const onionRef = useRef(onion / 100);

  modeRef.current = effectiveMode;
  hasBothRef.current = hasBoth;
  hasHeadRef.current = hasHead;
  swipeRef.current = swipe;
  onionRef.current = onion / 100;

  useEffect(() => {
    hudRef.current?.style.setProperty("--swipe", String(swipe));
  }, [swipe]);

  const animateCamera = useCallback((endPos: THREE.Vector3, endTarget: THREE.Vector3) => {
    const ctx = ctxRef.current;
    if (!ctx) return;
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
  }, []);

  const moveCameraToPreset = useCallback(
    (preset: CameraPreset) => {
      const ctx = ctxRef.current;
      if (!ctx) return;
      setActivePreset(preset);
      const endPos = presetPosition(preset, ctx.center, ctx.radius);
      animateCamera(endPos, ctx.center.clone());
    },
    [animateCamera],
  );

  const zoomToChange = useCallback(() => {
    const ctx = ctxRef.current;
    if (!ctx || !meshDiff?.change_bbox_min || !meshDiff?.change_bbox_max) return;
    const min = meshDiff.change_bbox_min;
    const max = meshDiff.change_bbox_max;
    const changeCenter = new THREE.Vector3(
      0.5 * (min[0] + max[0]),
      0.5 * (min[1] + max[1]),
      0.5 * (min[2] + max[2]),
    );
    const halfDiag =
      Math.hypot(max[0] - min[0], max[1] - min[1], max[2] - min[2]) * 0.5;
    const radius = Math.max(halfDiag, 60);
    const endPos = presetPosition(activePreset, changeCenter, radius);
    animateCamera(endPos, changeCenter);
  }, [activePreset, animateCamera, meshDiff]);

  function onViewportKeyDown(event: React.KeyboardEvent<HTMLDivElement>) {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    const key = event.key.toLowerCase();
    if (key === "1" || key === "r") moveCameraToPreset("iso");
    else if (key === "2") moveCameraToPreset("front");
    else if (key === "3") moveCameraToPreset("side");
    else if (key === "4") moveCameraToPreset("top");
    else if (key === "5") moveCameraToPreset("rear");
    else if (key === "w") setShowWire((v) => !v);
    else if (key === "g") setShowGrid((v) => !v);
  }

  // Initialize shared WebGL renderer + dual scenes
  useEffect(() => {
    const container = mountRef.current;
    if (!container) return;

    setWebglError(null);
    let renderer: THREE.WebGLRenderer;
    try {
      renderer = new THREE.WebGLRenderer({
        antialias: true,
        alpha: false,
        powerPreference: "high-performance",
      });
    } catch (err) {
      setWebglError(err instanceof Error ? err.message : "WebGL unavailable");
      return;
    }

    renderer.autoClear = false;
    renderer.setClearColor(theme.three.clearHex, 1);
    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    renderer.setSize(container.clientWidth || 760, container.clientHeight || 560);
    renderer.toneMapping = THREE.ACESFilmicToneMapping;
    renderer.toneMappingExposure = 1.15;
    renderer.domElement.style.display = "block";
    container.innerHTML = "";
    container.appendChild(renderer.domElement);

    const baseScene = new THREE.Scene();
    const headScene = new THREE.Scene();
    const baseLights = addStudioLights(baseScene, theme);
    const headLights = addStudioLights(headScene, theme);
    const baseGroup = new THREE.Group();
    const headGroup = new THREE.Group();
    baseScene.add(baseGroup);
    headScene.add(headGroup);

    const camera = new THREE.PerspectiveCamera(
      36,
      (container.clientWidth || 760) / Math.max(container.clientHeight || 560, 1),
      1,
      20000,
    );
    camera.up.set(0, 0, 1);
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
    headScene.add(probeMarker);

    const ctx: CompareSceneCtx = {
      renderer,
      camera,
      controls,
      baseScene,
      headScene,
      baseLights,
      headLights,
      baseGroup,
      headGroup,
      baseSolid: null,
      baseWire: null,
      baseGrid: null,
      headSolid: null,
      headWire: null,
      baseGhostWire: null,
      headGrid: null,
      probeMarker,
      headVertexDevs: null,
      center: new THREE.Vector3(200, 0, 700),
      radius: 600,
      minZ: 500,
      animTarget: null,
    };
    ctxRef.current = ctx;

    const onControlStart = () => {
      ctx.animTarget = null;
    };
    controls.addEventListener("start", onControlStart);

    const raycaster = new THREE.Raycaster();
    const pointer = new THREE.Vector2();
    let pointerDown = false;

    const onPointerDown = () => {
      pointerDown = true;
    };
    const onPointerUp = () => {
      pointerDown = false;
    };
    const onPointerLeave = () => {
      pointerDown = false;
      ctx.probeMarker.visible = false;
      setProbe(null);
    };
    const onPointerMove = (ev: PointerEvent) => {
      if (pointerDown || modeRef.current !== "diff" || !ctx.headSolid) {
        if (ctx.probeMarker.visible) {
          ctx.probeMarker.visible = false;
          setProbe(null);
        }
        return;
      }
      const rect = renderer.domElement.getBoundingClientRect();
      pointer.x = ((ev.clientX - rect.left) / rect.width) * 2 - 1;
      pointer.y = -((ev.clientY - rect.top) / rect.height) * 2 + 1;
      raycaster.setFromCamera(pointer, camera);
      const hits = raycaster.intersectObject(ctx.headSolid, false);
      if (hits.length > 0) {
        const hit = hits[0];
        ctx.probeMarker.position.copy(hit.point);
        ctx.probeMarker.visible = true;
        let devMm: number | null = null;
        if (ctx.headVertexDevs && hit.face && ctx.headVertexDevs.length > hit.face.c) {
          devMm =
            (ctx.headVertexDevs[hit.face.a] +
              ctx.headVertexDevs[hit.face.b] +
              ctx.headVertexDevs[hit.face.c]) /
            3;
        }
        setProbe({ x: hit.point.x, y: hit.point.y, z: hit.point.z, devMm });
      } else {
        ctx.probeMarker.visible = false;
        setProbe(null);
      }
    };

    const onDblClick = () => moveCameraToPreset("iso");

    renderer.domElement.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("pointerup", onPointerUp);
    renderer.domElement.addEventListener("pointermove", onPointerMove);
    renderer.domElement.addEventListener("pointerleave", onPointerLeave);
    renderer.domElement.addEventListener("dblclick", onDblClick);

    const ro = new ResizeObserver(() => {
      const w = container.clientWidth;
      const h = container.clientHeight;
      if (!w || !h) return;
      renderer.setSize(w, h);
    });
    ro.observe(container);

    let rafId = 0;
    const renderLoop = (now: number) => {
      rafId = requestAnimationFrame(renderLoop);
      if (ctx.animTarget) {
        const elapsed = now - ctx.animTarget.startTime;
        const u = Math.min(1, elapsed / ctx.animTarget.duration);
        const ease = 1 - Math.pow(1 - u, 3);
        camera.position.lerpVectors(ctx.animTarget.startPos, ctx.animTarget.endPos, ease);
        controls.target.lerpVectors(ctx.animTarget.startTarget, ctx.animTarget.endTarget, ease);
        if (u >= 1) ctx.animTarget = null;
      }
      controls.update();

      const size = new THREE.Vector2();
      renderer.getSize(size);
      const w = Math.max(size.x, 1);
      const h = Math.max(size.y, 1);

      renderer.setScissorTest(false);
      renderer.setViewport(0, 0, w, h);
      renderer.clear(true, true, false);
      renderer.setScissorTest(true);

      if (!hasBothRef.current) {
        camera.aspect = w / h;
        camera.updateProjectionMatrix();
        renderer.setViewport(0, 0, w, h);
        renderer.setScissor(0, 0, w, h);
        renderer.render(hasHeadRef.current ? headScene : baseScene, camera);
        return;
      }

      const curMode = modeRef.current;
      if (curMode === "side") {
        const half = Math.floor(w / 2);
        const rightW = Math.max(w - half, 1);
        camera.aspect = Math.max(half, 1) / h;
        camera.updateProjectionMatrix();
        renderer.setViewport(0, 0, half, h);
        renderer.setScissor(0, 0, half, h);
        renderer.render(baseScene, camera);

        renderer.setViewport(half, 0, rightW, h);
        renderer.setScissor(half, 0, rightW, h);
        renderer.render(headScene, camera);
      } else if (curMode === "swipe") {
        const x = Math.round(swipeRef.current * w);
        camera.aspect = w / h;
        camera.updateProjectionMatrix();
        renderer.setViewport(0, 0, w, h);
        if (x > 0) {
          renderer.setScissor(0, 0, x, h);
          renderer.render(baseScene, camera);
        }
        if (w - x > 0) {
          renderer.setScissor(x, 0, w - x, h);
          renderer.render(headScene, camera);
        }
      } else if (curMode === "onion") {
        camera.aspect = w / h;
        camera.updateProjectionMatrix();
        renderer.setViewport(0, 0, w, h);
        renderer.setScissor(0, 0, w, h);
        const t = onionRef.current;
        if (1 - t > 0.01) {
          renderer.render(baseScene, camera);
        }
        renderer.clearDepth();
        if (t > 0.01) {
          renderer.render(headScene, camera);
        }
      } else {
        camera.aspect = w / h;
        camera.updateProjectionMatrix();
        renderer.setViewport(0, 0, w, h);
        renderer.setScissor(0, 0, w, h);
        renderer.render(headScene, camera);
      }
    };

    const visibility = new IntersectionObserver(([entry]) => {
      cancelAnimationFrame(rafId);
      if (entry.isIntersecting) rafId = requestAnimationFrame(renderLoop);
    });
    visibility.observe(container);

    return () => {
      cancelAnimationFrame(rafId);
      visibility.disconnect();
      ro.disconnect();
      controls.removeEventListener("start", onControlStart);
      renderer.domElement.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("pointerup", onPointerUp);
      renderer.domElement.removeEventListener("pointermove", onPointerMove);
      renderer.domElement.removeEventListener("pointerleave", onPointerLeave);
      renderer.domElement.removeEventListener("dblclick", onDblClick);
      disposeGroup(baseGroup);
      disposeGroup(headGroup);
      controls.dispose();
      probeGeom.dispose();
      probeMat.dispose();
      renderer.dispose();
      ctxRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [moveCameraToPreset, hasAny]);

  // Upload base & head geometries
  useEffect(() => {
    const ctx = ctxRef.current;
    if (!ctx) return;

    disposeGroup(ctx.baseGroup);
    disposeGroup(ctx.headGroup);
    ctx.baseSolid = null;
    ctx.baseWire = null;
    ctx.baseGrid = null;
    ctx.headSolid = null;
    ctx.headWire = null;
    ctx.baseGhostWire = null;
    ctx.headGrid = null;
    ctx.headVertexDevs = null;

    const unionBox = new THREE.Box3();

    if (baseMesh && baseMesh.positions.length > 0) {
      const { geometry } = buildBufferGeometry(
        baseMesh,
        null,
        null,
        false,
        theme.three.unchangedRgb,
      );
      if (geometry.boundingBox) unionBox.union(geometry.boundingBox);

      const baseMat = new THREE.MeshStandardMaterial({
        color: theme.three.headNeutral,
        metalness: 0.14,
        roughness: 0.42,
        side: THREE.DoubleSide,
      });
      const baseSolid = new THREE.Mesh(geometry, baseMat);
      ctx.baseGroup.add(baseSolid);
      ctx.baseSolid = baseSolid;

      const baseWireMat = new THREE.MeshBasicMaterial({
        color: theme.three.headWire,
        wireframe: true,
        transparent: true,
        opacity: 0.24,
      });
      const baseWire = new THREE.Mesh(geometry.clone(), baseWireMat);
      ctx.baseGroup.add(baseWire);
      ctx.baseWire = baseWire;

      const ghostMat = new THREE.MeshBasicMaterial({
        color: theme.three.baseWire,
        wireframe: true,
        transparent: true,
        opacity: theme.three.baseWireOpacity,
      });
      const baseGhostWire = new THREE.Mesh(geometry.clone(), ghostMat);
      ctx.headGroup.add(baseGhostWire);
      ctx.baseGhostWire = baseGhostWire;
    }

    if (headMesh && headMesh.positions.length > 0) {
      const { geometry, vertexDevs } = buildBufferGeometry(
        headMesh,
        baseMesh,
        meshDiff,
        true,
        theme.three.unchangedRgb,
      );
      ctx.headVertexDevs = vertexDevs;
      if (geometry.boundingBox) unionBox.union(geometry.boundingBox);

      const headMat = new THREE.MeshStandardMaterial({
        color: theme.three.headNeutral,
        metalness: 0.14,
        roughness: 0.42,
        side: THREE.DoubleSide,
      });
      const headSolid = new THREE.Mesh(geometry, headMat);
      ctx.headGroup.add(headSolid);
      ctx.headSolid = headSolid;

      const headWireMat = new THREE.MeshBasicMaterial({
        color: theme.three.headWire,
        wireframe: true,
        transparent: true,
        opacity: 0.24,
      });
      const headWire = new THREE.Mesh(geometry.clone(), headWireMat);
      ctx.headGroup.add(headWire);
      ctx.headWire = headWire;
    }

    if (!unionBox.isEmpty()) {
      const center = new THREE.Vector3();
      const size = new THREE.Vector3();
      unionBox.getCenter(center);
      unionBox.getSize(size);
      const radius = Math.max(size.length() * 0.5, 100);
      ctx.center = center;
      ctx.radius = radius;
      ctx.minZ = unionBox.min.z;

      const bGrid = createStudioGrid(center, radius, unionBox.min.z, theme);
      const hGrid = createStudioGrid(center, radius, unionBox.min.z, theme);
      ctx.baseGroup.add(bGrid);
      ctx.headGroup.add(hGrid);
      ctx.baseGrid = bGrid;
      ctx.headGrid = hGrid;

      const isoPos = presetPosition("iso", center, radius);
      ctx.camera.position.copy(isoPos);
      ctx.controls.target.copy(center);
      ctx.controls.update();
      setActivePreset("iso");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [baseMesh, headMesh, meshDiff]);

  // Sync mode, materials, opacity, wire, grid, and theme without resetting camera
  useEffect(() => {
    const ctx = ctxRef.current;
    if (!ctx) return;

    ctx.renderer.setClearColor(theme.three.clearHex, 1);
    updateStudioLights(ctx.baseLights, theme);
    updateStudioLights(ctx.headLights, theme);
    (ctx.probeMarker.material as THREE.MeshBasicMaterial).color.setHex(theme.three.probeColor);

    const t = onion / 100;

    if (ctx.baseSolid) {
      const mat = ctx.baseSolid.material as THREE.MeshStandardMaterial;
      if (effectiveMode === "onion" && hasBoth) {
        mat.color.setHex(BASE_AMBER);
        mat.transparent = true;
        mat.opacity = Math.max(0, 1 - t);
        mat.depthWrite = true;
      } else {
        mat.color.setHex(theme.three.headNeutral);
        mat.transparent = false;
        mat.opacity = 1;
        mat.depthWrite = true;
      }
      mat.needsUpdate = true;
    }

    if (ctx.headSolid) {
      const mat = ctx.headSolid.material as THREE.MeshStandardMaterial;
      if (effectiveMode === "diff" && hasBoth) {
        mat.color.setHex(0xffffff);
        mat.vertexColors = true;
        mat.transparent = false;
        mat.opacity = 1;
        mat.depthWrite = true;
      } else if (effectiveMode === "onion" && hasBoth) {
        mat.color.setHex(theme.three.headNeutral);
        mat.vertexColors = false;
        mat.transparent = true;
        mat.opacity = Math.max(0, t);
        mat.depthWrite = true;
      } else {
        mat.color.setHex(theme.three.headNeutral);
        mat.vertexColors = false;
        mat.transparent = false;
        mat.opacity = 1;
        mat.depthWrite = true;
      }
      mat.needsUpdate = true;
    }

    if (ctx.baseWire) {
      ctx.baseWire.visible = showWire;
      (ctx.baseWire.material as THREE.MeshBasicMaterial).color.setHex(theme.three.headWire);
    }
    if (ctx.headWire) {
      ctx.headWire.visible = showWire;
      (ctx.headWire.material as THREE.MeshBasicMaterial).color.setHex(theme.three.headWire);
    }
    if (ctx.baseGhostWire) {
      ctx.baseGhostWire.visible = effectiveMode === "diff" && hasBoth;
      const m = ctx.baseGhostWire.material as THREE.MeshBasicMaterial;
      m.color.setHex(theme.three.baseWire);
      m.opacity = theme.three.baseWireOpacity;
    }

    if (ctx.baseGrid) {
      ctx.baseGroup.remove(ctx.baseGrid);
      ctx.baseGrid.geometry.dispose();
      const nextGrid = createStudioGrid(ctx.center, ctx.radius, ctx.minZ, theme);
      nextGrid.visible = showGrid;
      ctx.baseGroup.add(nextGrid);
      ctx.baseGrid = nextGrid;
    }
    if (ctx.headGrid) {
      ctx.headGroup.remove(ctx.headGrid);
      ctx.headGrid.geometry.dispose();
      const nextGrid = createStudioGrid(ctx.center, ctx.radius, ctx.minZ, theme);
      nextGrid.visible = showGrid;
      ctx.headGroup.add(nextGrid);
      ctx.headGrid = nextGrid;
    }

    if (effectiveMode !== "diff") {
      ctx.probeMarker.visible = false;
      setProbe(null);
    }
  }, [effectiveMode, hasBoth, onion, showWire, showGrid, theme, baseMesh, headMesh, meshDiff]);

  function updateSwipeFromClientX(clientX: number) {
    const hud = hudRef.current;
    if (!hud) return;
    const rect = hud.getBoundingClientRect();
    if (rect.width <= 0) return;
    const next = Math.max(0, Math.min(1, (clientX - rect.left) / rect.width));
    setSwipe(next);
  }

  function onSwipePointerDown(event: React.PointerEvent<HTMLDivElement>) {
    event.stopPropagation();
    event.currentTarget.setPointerCapture(event.pointerId);
    event.currentTarget.focus({ preventScroll: true });
    updateSwipeFromClientX(event.clientX);
  }

  function onSwipePointerMove(event: React.PointerEvent<HTMLDivElement>) {
    if (!event.currentTarget.hasPointerCapture(event.pointerId)) return;
    event.stopPropagation();
    updateSwipeFromClientX(event.clientX);
  }

  function onSwipeKeyDown(event: React.KeyboardEvent<HTMLDivElement>) {
    const step = event.shiftKey ? 0.1 : 0.02;
    if (event.key === "ArrowRight") {
      event.preventDefault();
      setSwipe((v) => Math.min(1, Number((v + step).toFixed(4))));
    } else if (event.key === "ArrowLeft") {
      event.preventDefault();
      setSwipe((v) => Math.max(0, Number((v - step).toFixed(4))));
    } else if (event.key === "Home") {
      event.preventDefault();
      setSwipe(0);
    } else if (event.key === "End") {
      event.preventDefault();
      setSwipe(1);
    }
  }

  if (!hasAny) {
    return (
      <div className="mc-viewport mc-viewport--empty">
        <div className="cad-empty" role="status">
          {loading ? (
            <span className="spinner" aria-hidden="true" />
          ) : (
            <svg
              viewBox="0 0 24 24"
              width="24"
              height="24"
              fill="none"
              stroke="currentColor"
              strokeWidth="1.45"
              aria-hidden="true"
            >
              <path
                d="m12 3 8 4.5v9L12 21l-8-4.5v-9L12 3Zm0 9 8-4.5M12 12 4 7.5M12 12v9"
                strokeLinejoin="round"
              />
            </svg>
          )}
          <strong>{loading ? "Loading geometry…" : "No mesh preview"}</strong>
          {!loading && (
            <span>
              {meshPath
                ? "This STL could not be decoded for preview."
                : "Select a snapshot with an STL file or run the geometry pipeline."}
            </span>
          )}
        </div>
      </div>
    );
  }

  const maxDevMm = meshDiff?.max_dev_mm ?? 0;
  const anyDecimated = Boolean(baseMesh?.decimated || headMesh?.decimated);

  return (
    <div className="mc-viewport">
      <div
        ref={mountRef}
        className={`mc-canvas-mount ${loading ? "is-loading" : ""}`}
        tabIndex={0}
        aria-label="3D model comparison. Use keys 1–5 for camera presets."
        onKeyDown={onViewportKeyDown}
        onPointerDown={(e) => e.currentTarget.focus({ preventScroll: true })}
      />

      <div ref={hudRef} className="mc-hud">
        {hasBoth && effectiveMode === "side" && (
          <>
            <div className="mc-split-divider" aria-hidden="true" />
            <div className="mc-pane-label mc-pane-label--left">Base · {baseLabel}</div>
            <div className="mc-pane-label mc-pane-label--right-half">Head · {headLabel}</div>
          </>
        )}

        {hasBoth && effectiveMode === "swipe" && (
          <>
            <div className="mc-pane-label mc-pane-label--left">Base · {baseLabel}</div>
            <div className="mc-pane-label mc-pane-label--right">Head · {headLabel}</div>
            <div
              className="mc-swipe-rail"
              role="slider"
              aria-label="Swipe position"
              aria-valuemin={0}
              aria-valuemax={100}
              aria-valuenow={Math.round(swipe * 100)}
              tabIndex={0}
              onPointerDown={onSwipePointerDown}
              onPointerMove={onSwipePointerMove}
              onKeyDown={onSwipeKeyDown}
            >
              <div className="mc-swipe-line" aria-hidden="true" />
              <div className="mc-swipe-knob" aria-hidden="true">
                ↔
              </div>
            </div>
          </>
        )}

        {!hasBoth && (
          <div className="mc-pane-label mc-pane-label--left">
            {hasHead ? `Added in head · ${headLabel}` : `Removed in head · ${baseLabel}`}
          </div>
        )}

        <div className="mc-hud-top">
          <div className="mc-hud-top-left">
            {meshPath && (
              <span className="mc-mesh-title" title={meshPath}>
                {meshPath}
              </span>
            )}
            <div className="cad-seg-bar" role="group" aria-label="Comparison view mode">
              {MODES.map((m) => {
                const disabled = !hasBoth || (m.id === "diff" && diffDisabled);
                const pressed = effectiveMode === m.id && !disabled;
                return (
                  <button
                    key={m.id}
                    type="button"
                    className={`cad-seg-btn ${pressed ? "is-active" : ""}`}
                    aria-pressed={pressed}
                    disabled={disabled}
                    onClick={() => onModeChange(m.id)}
                  >
                    {m.label}
                  </button>
                );
              })}
            </div>
            {loading && (
              <span className="cad-loading-pill">
                <span className="spinner" />
                Decoding preview…
              </span>
            )}
            {meshDiff?.geometry_identical && (
              <span className="mc-banner">Geometry identical</span>
            )}
            {webglError && <span className="mc-error">WebGL error: {webglError}</span>}
          </div>

          <div className="mc-hud-top-right">
            <div className="cad-seg-bar" role="group" aria-label="Camera orientation">
              {PRESETS.map((p) => (
                <button
                  key={p.id}
                  type="button"
                  title={`${p.label} (${p.keyHint})`}
                  className={`cad-seg-btn ${activePreset === p.id ? "is-active" : ""}`}
                  aria-pressed={activePreset === p.id}
                  disabled={Boolean(webglError)}
                  onClick={() => moveCameraToPreset(p.id)}
                >
                  {p.label}
                </button>
              ))}
            </div>
          </div>
        </div>

        <div className="mc-hud-bottom">
          <div className="mc-status-row">
            <div className="cad-probe-slot">
              {effectiveMode === "onion" && hasBoth ? (
                <label className="mc-onion-bar">
                  <span>Base ↔ Head</span>
                  <input
                    type="range"
                    aria-label="Base to Head blend"
                    min={0}
                    max={100}
                    value={onion}
                    onChange={(e) => setOnion(Number(e.target.value))}
                  />
                  <span className="mono">{onion}%</span>
                </label>
              ) : probe ? (
                <div className="cad-probe">
                  X {probe.x.toFixed(1)} · Y {probe.y.toFixed(1)} · Z {probe.z.toFixed(1)} mm
                  {probe.devMm !== null && (
                    <span
                      className={
                        probe.devMm > maxDevMm * 0.5
                          ? "mc-probe-dev-high"
                          : "mc-probe-dev-low"
                      }
                    >
                      Δ {probe.devMm.toFixed(2)} mm
                    </span>
                  )}
                </div>
              ) : (
                <div className="cad-hint">
                  Orbit: drag · Pan: right-drag · Zoom: scroll
                </div>
              )}
            </div>

            {effectiveMode === "diff" && meshDiff && (
              <div className="cad-legend">
                <div className="cad-legend-title">
                  <span>Hausdorff Δ</span>
                  <span className="mono">{meshDiff.max_dev_mm.toFixed(2)} mm</span>
                </div>
                <div className="cad-legend-bar" />
                <div className="cad-legend-ticks">
                  <span>0.0</span>
                  <span>p95 {meshDiff.p95_dev_mm.toFixed(1)}</span>
                  <span>{meshDiff.max_dev_mm.toFixed(1)}</span>
                </div>
                <div className="mc-legend-note">Deviation magnitude</div>
              </div>
            )}
          </div>

          {!webglError && (
            <div className="mc-footer-bar" role="toolbar" aria-label="Model comparison controls">
              <div className="mc-footer-controls">
                <button
                  type="button"
                  title="Wireframe (W)"
                  aria-pressed={showWire}
                  className={`cad-seg-btn ${showWire ? "is-active" : ""}`}
                  onClick={() => setShowWire((v) => !v)}
                >
                  Wire
                </button>
                <button
                  type="button"
                  title="Ground grid (G)"
                  aria-pressed={showGrid}
                  className={`cad-seg-btn ${showGrid ? "is-active" : ""}`}
                  onClick={() => setShowGrid((v) => !v)}
                >
                  Grid
                </button>
                <button
                  type="button"
                  className="cad-seg-btn"
                  disabled={!canZoomToChange}
                  onClick={zoomToChange}
                >
                  Zoom to change
                </button>
              </div>
              <div className="mc-footer-meta">
                {baseMesh && (
                  <span>
                    Base {baseMesh.preview_triangle_count.toLocaleString()} /{" "}
                    {baseMesh.original_triangle_count.toLocaleString()}
                  </span>
                )}
                {headMesh && (
                  <span>
                    Head {headMesh.preview_triangle_count.toLocaleString()} /{" "}
                    {headMesh.original_triangle_count.toLocaleString()}
                  </span>
                )}
                {anyDecimated && <span>decimated preview</span>}
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
