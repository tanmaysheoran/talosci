import React, { useCallback, useEffect, useRef, useState } from "react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import type { ThemeSpec } from "../themes";
import type { GeometryCheckReport, MeshGeomDiff, PreviewMeshData } from "../types";
import "./Viewport3D.css";

type DisplayMode = "heatmap_overlay" | "heatmap" | "overlay" | "split" | "head" | "base";
type CameraPreset = "iso" | "front" | "side" | "top" | "rear";

interface Viewport3DProps {
  baseMesh: PreviewMeshData | null;
  headMesh: PreviewMeshData | null;
  meshDiff: MeshGeomDiff | null;
  geometryCheck: GeometryCheckReport | null;
  meshPath: string;
  baseLabel: string;
  headLabel: string;
  loading: boolean;
  expanded: boolean;
  onToggleExpand: () => void;
  initialMode?: DisplayMode;
  meshPaths?: string[];
  selectMesh?: (path: string) => void;
  theme: ThemeSpec;
}

interface ProbeInfo {
  x: number;
  y: number;
  z: number;
  devMm: number | null;
}

function deviationToRgb(
  tRaw: number,
  unchangedRgb: [number, number, number]
): [number, number, number] {
  const t = Math.max(0, Math.min(1, tRaw));
  if (t <= 0.002) {
    return unchangedRgb;
  }
  const stops: Array<[number, [number, number, number]]> = [
    [0.0, [0.15, 0.39, 0.92]], // cobalt
    [0.32, [0.06, 0.72, 0.51]], // emerald
    [0.65, [0.96, 0.62, 0.04]], // amber
    [1.0, [0.94, 0.27, 0.27]], // crimson
  ];
  for (let i = 0; i < stops.length - 1; i++) {
    const [t0, c0] = stops[i];
    const [t1, c1] = stops[i + 1];
    if (t >= t0 && t <= t1) {
      const u = (t - t0) / Math.max(t1 - t0, 1e-6);
      return [
        c0[0] + (c1[0] - c0[0]) * u,
        c0[1] + (c1[1] - c0[1]) * u,
        c0[2] + (c1[2] - c0[2]) * u,
      ];
    }
  }
  return [0.94, 0.27, 0.27];
}

function buildBufferGeometry(
  mesh: PreviewMeshData,
  baseMeshForCompare: PreviewMeshData | null,
  meshDiff: MeshGeomDiff | null,
  computeHeatmap: boolean,
  unchangedRgb: [number, number, number]
): { geometry: THREE.BufferGeometry; vertexDevs: Float32Array | null } {
  const geom = new THREE.BufferGeometry();
  const pos = new Float32Array(mesh.positions);
  const idx = new Uint32Array(mesh.indices);
  geom.setAttribute("position", new THREE.BufferAttribute(pos, 3));
  geom.setIndex(new THREE.BufferAttribute(idx, 1));

  if (mesh.normals && mesh.normals.length === mesh.positions.length) {
    geom.setAttribute("normal", new THREE.BufferAttribute(new Float32Array(mesh.normals), 3));
  } else {
    geom.computeVertexNormals();
  }

  let vertexDevs: Float32Array | null = null;

  if (computeHeatmap) {
    const vCount = pos.length / 3;
    const devs = new Float32Array(vCount);
    const colors = new Float32Array(vCount * 3);
    const maxDev = Math.max(meshDiff?.max_dev_mm ?? 0, 1e-4);
    const samples = meshDiff?.heatmap_samples ?? [];

    const baseVertSet = new Set<string>();
    if (baseMeshForCompare && baseMeshForCompare.positions.length > 0) {
      const bp = baseMeshForCompare.positions;
      for (let i = 0; i < bp.length; i += 3) {
        baseVertSet.add(
          `${Math.round(bp[i] * 20)},${Math.round(bp[i + 1] * 20)},${Math.round(bp[i + 2] * 20)}`
        );
      }
    }

    const cellSize = Math.max(
      12,
      Math.max(
        mesh.bbox_max[0] - mesh.bbox_min[0],
        mesh.bbox_max[1] - mesh.bbox_min[1],
        mesh.bbox_max[2] - mesh.bbox_min[2]
      ) / 28
    );
    const invCell = 1 / cellSize;
    const grid = new Map<string, number[]>();
    for (let s = 0; s < samples.length; s++) {
      const pt = samples[s][0];
      const key = `${Math.floor(pt[0] * invCell)},${Math.floor(pt[1] * invCell)},${Math.floor(pt[2] * invCell)}`;
      let arr = grid.get(key);
      if (!arr) {
        arr = [];
        grid.set(key, arr);
      }
      arr.push(s);
    }

    const cMin = meshDiff?.change_bbox_min ?? null;
    const cMax = meshDiff?.change_bbox_max ?? null;
    const pad = 2.0;

    for (let v = 0; v < vCount; v++) {
      const x = pos[v * 3];
      const y = pos[v * 3 + 1];
      const z = pos[v * 3 + 2];

      let dev = 0;
      if (meshDiff && !meshDiff.geometry_identical && samples.length > 0) {
        const keyBase = `${Math.round(x * 20)},${Math.round(y * 20)},${Math.round(z * 20)}`;
        const insideChangeBox =
          !cMin ||
          !cMax ||
          (x >= cMin[0] - pad &&
            x <= cMax[0] + pad &&
            y >= cMin[1] - pad &&
            y <= cMax[1] + pad &&
            z >= cMin[2] - pad &&
            z <= cMax[2] + pad);

        if (!baseVertSet.has(keyBase) && insideChangeBox) {
          const gx = Math.floor(x * invCell);
          const gy = Math.floor(y * invCell);
          const gz = Math.floor(z * invCell);
          let bestD2 = Infinity;
          let bestDev = 0;

          for (let dx = -1; dx <= 1; dx++) {
            for (let dy = -1; dy <= 1; dy++) {
              for (let dz = -1; dz <= 1; dz++) {
                const bucket = grid.get(`${gx + dx},${gy + dy},${gz + dz}`);
                if (!bucket) continue;
                for (let bi = 0; bi < bucket.length; bi++) {
                  const sIdx = bucket[bi];
                  const sp = samples[sIdx][0];
                  const d2 =
                    (x - sp[0]) * (x - sp[0]) +
                    (y - sp[1]) * (y - sp[1]) +
                    (z - sp[2]) * (z - sp[2]);
                  if (d2 < bestD2) {
                    bestD2 = d2;
                    bestDev = samples[sIdx][1];
                  }
                }
              }
            }
          }

          if (bestD2 === Infinity) {
            const step = Math.max(1, Math.floor(samples.length / 256));
            for (let s = 0; s < samples.length; s += step) {
              const sp = samples[s][0];
              const d2 =
                (x - sp[0]) * (x - sp[0]) +
                (y - sp[1]) * (y - sp[1]) +
                (z - sp[2]) * (z - sp[2]);
              if (d2 < bestD2) {
                bestD2 = d2;
                bestDev = samples[s][1];
              }
            }
          }
          dev = bestDev;
        }
      }

      devs[v] = dev;
      const [r, g, b] = deviationToRgb(dev / maxDev, unchangedRgb);
      colors[v * 3] = r;
      colors[v * 3 + 1] = g;
      colors[v * 3 + 2] = b;
    }

    geom.setAttribute("color", new THREE.BufferAttribute(colors, 3));
    vertexDevs = devs;
  }

  geom.computeBoundingBox();
  geom.computeBoundingSphere();
  return { geometry: geom, vertexDevs };
}

export const Viewport3D: React.FC<Viewport3DProps> = ({
  baseMesh,
  headMesh,
  meshDiff,
  geometryCheck,
  meshPath,
  baseLabel,
  headLabel,
  loading,
  expanded,
  onToggleExpand,
  initialMode = "heatmap_overlay",
  meshPaths,
  selectMesh,
  theme,
}) => {
  const mountRef = useRef<HTMLDivElement | null>(null);
  const [preferredMode, setMode] = useState<DisplayMode>(initialMode);
  const [activePreset, setActivePreset] = useState<CameraPreset>("iso");
  const [showWire, setShowWire] = useState(false);
  const [showLegalityBox, setShowLegalityBox] = useState(true);
  const [showGrid, setShowGrid] = useState(true);
  const [autoRotate, setAutoRotate] = useState(false);
  const [baseOpacity, setBaseOpacity] = useState(0.42);
  const [probe, setProbe] = useState<ProbeInfo | null>(null);
  const [webglError, setWebglError] = useState<string | null>(null);

  const sceneCtxRef = useRef<{
    renderer: THREE.WebGLRenderer;
    scene: THREE.Scene;
    camera: THREE.PerspectiveCamera;
    controls: OrbitControls;
    hemi: THREE.HemisphereLight;
    keyLight: THREE.DirectionalLight;
    fillLight: THREE.DirectionalLight;
    rootGroup: THREE.Group;
    headSolid: THREE.Mesh | null;
    headWire: THREE.Mesh | null;
    baseSolid: THREE.Mesh | null;
    baseWire: THREE.Mesh | null;
    legalityLines: THREE.LineSegments | null;
    gridHelper: THREE.GridHelper | null;
    probeMarker: THREE.Mesh;
    headVertexDevs: Float32Array | null;
    center: THREE.Vector3;
    radius: number;
    minZ: number;
    animTarget: {
      startPos: THREE.Vector3;
      endPos: THREE.Vector3;
      startTarget: THREE.Vector3;
      endTarget: THREE.Vector3;
      startTime: number;
      duration: number;
    } | null;
  } | null>(null);

  const activeMesh = headMesh ?? baseMesh;
  const hasMesh = activeMesh !== null;
  const hasBoth = Boolean(headMesh && baseMesh);
  const revisionLabel = hasBoth ? `${baseLabel} → ${headLabel}` : headMesh ? headLabel : baseLabel;
  const mode: DisplayMode = hasBoth
    ? (!meshDiff && preferredMode.startsWith("heatmap") ? "overlay" : preferredMode)
    : headMesh ? "head" : "base";
  const maxDevMm = meshDiff?.max_dev_mm ?? 0;
  const hasViolations = (geometryCheck?.violations?.length ?? 0) > 0;

  const moveCameraToPreset = useCallback((preset: CameraPreset) => {
    const ctx = sceneCtxRef.current;
    if (!ctx) return;
    setActivePreset(preset);
    const { center, radius, camera, controls } = ctx;
    const dist = Math.max(radius * 2.25, 180);
    const endPos = center.clone();
    switch (preset) {
      case "iso":
        endPos.add(new THREE.Vector3(dist * 0.7, -dist * 0.84, dist * 0.4));
        break;
      case "front":
        endPos.add(new THREE.Vector3(-dist * 1.15, 0, dist * 0.06));
        break;
      case "rear":
        endPos.add(new THREE.Vector3(dist * 1.15, 0, dist * 0.06));
        break;
      case "side":
        endPos.add(new THREE.Vector3(0, -dist * 1.18, dist * 0.04));
        break;
      case "top":
        endPos.add(new THREE.Vector3(0.01, -0.01, dist * 1.24));
        break;
    }
    if (window.matchMedia("(prefers-reduced-motion: reduce)").matches) {
      ctx.animTarget = null;
      camera.position.copy(endPos);
      controls.target.copy(center);
      controls.update();
      return;
    }
    ctx.animTarget = {
      startPos: camera.position.clone(),
      endPos,
      startTarget: controls.target.clone(),
      endTarget: center.clone(),
      startTime: performance.now(),
      duration: 280,
    };
  }, []);

  function onViewportKeyDown(event: React.KeyboardEvent<HTMLDivElement>) {
    if (event.metaKey || event.ctrlKey || event.altKey) return;
    const key = event.key.toLowerCase();
    if (key === "1" || key === "r") moveCameraToPreset("iso");
    else if (key === "2") moveCameraToPreset("front");
    else if (key === "3") moveCameraToPreset("side");
    else if (key === "4") moveCameraToPreset("top");
    else if (key === "5") moveCameraToPreset("rear");
    else if (key === "w") setShowWire((v) => !v);
    else if (key === "l" && geometryCheck) setShowLegalityBox((v) => !v);
    else if (key === "g") setShowGrid((v) => !v);
  }

  // Initialize WebGL CAD scene once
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

    renderer.setClearColor(theme.three.clearHex, 1);
    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    renderer.setSize(container.clientWidth || 760, container.clientHeight || 560);
    renderer.toneMapping = THREE.ACESFilmicToneMapping;
    renderer.toneMappingExposure = 1.15;
    renderer.domElement.style.display = "block";
    container.innerHTML = "";
    container.appendChild(renderer.domElement);

    const scene = new THREE.Scene();

    const camera = new THREE.PerspectiveCamera(
      36,
      (container.clientWidth || 760) / Math.max(container.clientHeight || 560, 1),
      1,
      20000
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

    const hemi = new THREE.HemisphereLight(
      theme.three.hemiSky,
      theme.three.hemiGround,
      theme.three.hemiIntensity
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

    const rootGroup = new THREE.Group();
    scene.add(rootGroup);

    const probeGeom = new THREE.SphereGeometry(4.5, 16, 16);
    const probeMat = new THREE.MeshBasicMaterial({ color: theme.three.probeColor });
    const probeMarker = new THREE.Mesh(probeGeom, probeMat);
    probeMarker.visible = false;
    scene.add(probeMarker);

    const ctx = {
      renderer,
      scene,
      camera,
      controls,
      hemi,
      keyLight,
      fillLight,
      rootGroup,
      headSolid: null as THREE.Mesh | null,
      headWire: null as THREE.Mesh | null,
      baseSolid: null as THREE.Mesh | null,
      baseWire: null as THREE.Mesh | null,
      legalityLines: null as THREE.LineSegments | null,
      gridHelper: null as THREE.GridHelper | null,
      probeMarker,
      headVertexDevs: null as Float32Array | null,
      center: new THREE.Vector3(200, 0, 700),
      radius: 600,
      minZ: 500,
      animTarget: null as {
        startPos: THREE.Vector3;
        endPos: THREE.Vector3;
        startTarget: THREE.Vector3;
        endTarget: THREE.Vector3;
        startTime: number;
        duration: number;
      } | null,
    };
    sceneCtxRef.current = ctx;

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
      if (pointerDown) return;
      const targetMesh =
        ctx.headSolid && ctx.headSolid.visible
          ? ctx.headSolid
          : ctx.baseSolid && ctx.baseSolid.visible
            ? ctx.baseSolid
            : null;
      if (!targetMesh) {
        ctx.probeMarker.visible = false;
        setProbe(null);
        return;
      }
      const rect = renderer.domElement.getBoundingClientRect();
      pointer.x = ((ev.clientX - rect.left) / rect.width) * 2 - 1;
      pointer.y = -((ev.clientY - rect.top) / rect.height) * 2 + 1;
      raycaster.setFromCamera(pointer, camera);
      const hits = raycaster.intersectObject(targetMesh, false);
      if (hits.length > 0) {
        const hit = hits[0];
        ctx.probeMarker.position.copy(hit.point);
        ctx.probeMarker.visible = true;
        let devMm: number | null = null;
        if (
          targetMesh === ctx.headSolid &&
          ctx.headVertexDevs &&
          hit.face &&
          ctx.headVertexDevs.length > hit.face.c
        ) {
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
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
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
      renderer.render(scene, camera);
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
      controls.dispose();
      probeGeom.dispose();
      probeMat.dispose();
      renderer.dispose();
      sceneCtxRef.current = null;
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [moveCameraToPreset, hasMesh]);

  // Upload decoded Base & Head geometries + legality box
  useEffect(() => {
    const ctx = sceneCtxRef.current;
    if (!ctx) return;

    while (ctx.rootGroup.children.length > 0) {
      const ch = ctx.rootGroup.children[0];
      ctx.rootGroup.remove(ch);
      if (ch instanceof THREE.Mesh || ch instanceof THREE.LineSegments) {
        ch.geometry.dispose();
        if (Array.isArray(ch.material)) ch.material.forEach((m) => m.dispose());
        else ch.material.dispose();
      }
    }
    ctx.headSolid = null;
    ctx.headWire = null;
    ctx.baseSolid = null;
    ctx.baseWire = null;
    ctx.legalityLines = null;
    ctx.gridHelper = null;
    ctx.headVertexDevs = null;

    const unionBox = new THREE.Box3();

    if (headMesh && headMesh.positions.length > 0) {
      const { geometry, vertexDevs } = buildBufferGeometry(
        headMesh,
        baseMesh,
        meshDiff,
        true,
        theme.three.unchangedRgb
      );
      ctx.headVertexDevs = vertexDevs;
      if (geometry.boundingBox) unionBox.union(geometry.boundingBox);

      const solidMat = new THREE.MeshPhysicalMaterial({
        vertexColors: true,
        roughness: 0.34,
        metalness: 0.14,
        clearcoat: 0.3,
        clearcoatRoughness: 0.25,
        polygonOffset: true,
        polygonOffsetFactor: 1,
        polygonOffsetUnits: 1,
        side: THREE.DoubleSide,
      });
      const headSolid = new THREE.Mesh(geometry, solidMat);
      ctx.rootGroup.add(headSolid);
      ctx.headSolid = headSolid;

      const wireMat = new THREE.MeshBasicMaterial({
        color: theme.three.headWire,
        wireframe: true,
        transparent: true,
        opacity: 0.16,
      });
      const headWire = new THREE.Mesh(geometry.clone(), wireMat);
      ctx.rootGroup.add(headWire);
      ctx.headWire = headWire;
    }

    if (baseMesh && baseMesh.positions.length > 0) {
      const { geometry } = buildBufferGeometry(
        baseMesh,
        null,
        null,
        false,
        theme.three.unchangedRgb
      );
      if (geometry.boundingBox) unionBox.union(geometry.boundingBox);

      const baseSolidMat = new THREE.MeshPhysicalMaterial({
        color: 0xd97706,
        roughness: 0.42,
        metalness: 0.12,
        transparent: true,
        opacity: baseOpacity,
        depthWrite: false,
        side: THREE.DoubleSide,
      });
      const baseSolid = new THREE.Mesh(geometry, baseSolidMat);
      ctx.rootGroup.add(baseSolid);
      ctx.baseSolid = baseSolid;

      const baseWireMat = new THREE.MeshBasicMaterial({
        color: theme.three.baseWire,
        wireframe: true,
        transparent: true,
        opacity: theme.three.baseWireOpacity,
      });
      const baseWire = new THREE.Mesh(geometry.clone(), baseWireMat);
      ctx.rootGroup.add(baseWire);
      ctx.baseWire = baseWire;
    }

    if (geometryCheck?.legality_box_mm) {
      const box = geometryCheck.legality_box_mm;
      const sx = box.x[1] - box.x[0];
      const sy = box.y[1] - box.y[0];
      const sz = box.z[1] - box.z[0];
      const boxGeo = new THREE.BoxGeometry(sx, sy, sz);
      const edges = new THREE.EdgesGeometry(boxGeo);
      boxGeo.dispose();
      const lineMat = new THREE.LineBasicMaterial({
        color: hasViolations ? 0xef4444 : theme.three.legalityOk,
        transparent: true,
        opacity: hasViolations ? 0.78 : 0.48,
      });
      const lines = new THREE.LineSegments(edges, lineMat);
      lines.position.set(
        0.5 * (box.x[0] + box.x[1]),
        0.5 * (box.y[0] + box.y[1]),
        0.5 * (box.z[0] + box.z[1])
      );
      ctx.rootGroup.add(lines);
      ctx.legalityLines = lines;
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

      const gridSize = Math.ceil((radius * 3.6) / 100) * 100;
      const grid = new THREE.GridHelper(
        gridSize,
        28,
        theme.three.gridCenter,
        theme.three.gridLines
      );
      grid.rotation.x = Math.PI / 2;
      grid.position.set(center.x, center.y, unionBox.min.z - 28);
      ctx.rootGroup.add(grid);
      ctx.gridHelper = grid;

      const axes = new THREE.AxesHelper(radius * 0.28);
      axes.position.set(unionBox.min.x - 42, unionBox.min.y - 42, unionBox.min.z - 26);
      ctx.rootGroup.add(axes);

      const dist = Math.max(radius * 2.25, 180);
      ctx.camera.position.set(
        center.x + dist * 0.7,
        center.y - dist * 0.84,
        center.z + dist * 0.4
      );
      ctx.controls.target.copy(center);
      ctx.controls.update();
      setActivePreset("iso");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [baseMesh, headMesh, meshDiff, geometryCheck, hasViolations]);

  // Live theme sync onto the WebGL studio without resetting user camera orbit!
  useEffect(() => {
    const ctx = sceneCtxRef.current;
    if (!ctx) return;

    ctx.renderer.setClearColor(theme.three.clearHex, 1);
    ctx.hemi.color.setHex(theme.three.hemiSky);
    ctx.hemi.groundColor.setHex(theme.three.hemiGround);
    ctx.hemi.intensity = theme.three.hemiIntensity;
    ctx.keyLight.intensity = theme.three.keyIntensity;
    ctx.fillLight.intensity = theme.three.fillIntensity;
    (ctx.probeMarker.material as THREE.MeshBasicMaterial).color.setHex(theme.three.probeColor);

    if (ctx.headWire) {
      (ctx.headWire.material as THREE.MeshBasicMaterial).color.setHex(theme.three.headWire);
    }
    if (ctx.baseWire) {
      const m = ctx.baseWire.material as THREE.MeshBasicMaterial;
      m.color.setHex(theme.three.baseWire);
      m.opacity = theme.three.baseWireOpacity;
    }
    if (ctx.legalityLines && !hasViolations) {
      (ctx.legalityLines.material as THREE.LineBasicMaterial).color.setHex(theme.three.legalityOk);
    }
    if (ctx.gridHelper) {
      const vis = ctx.gridHelper.visible;
      ctx.rootGroup.remove(ctx.gridHelper);
      ctx.gridHelper.geometry.dispose();
      if (Array.isArray(ctx.gridHelper.material)) {
        ctx.gridHelper.material.forEach((m) => m.dispose());
      } else {
        ctx.gridHelper.material.dispose();
      }
      const gridSize = Math.ceil((ctx.radius * 3.6) / 100) * 100;
      const grid = new THREE.GridHelper(
        gridSize,
        28,
        theme.three.gridCenter,
        theme.three.gridLines
      );
      grid.rotation.x = Math.PI / 2;
      grid.position.set(ctx.center.x, ctx.center.y, ctx.minZ - 28);
      grid.visible = vis;
      ctx.rootGroup.add(grid);
      ctx.gridHelper = grid;
    }
    // Re-tint unchanged vertices smoothly for light vs dark studio
    if (ctx.headSolid && ctx.headVertexDevs) {
      const colAttr = ctx.headSolid.geometry.getAttribute("color") as
        | THREE.BufferAttribute
        | undefined;
      if (colAttr) {
        const maxDev = Math.max(meshDiff?.max_dev_mm ?? 0, 1e-4);
        for (let v = 0; v < ctx.headVertexDevs.length; v++) {
          const [r, g, b] = deviationToRgb(
            ctx.headVertexDevs[v] / maxDev,
            theme.three.unchangedRgb
          );
          colAttr.setXYZ(v, r, g, b);
        }
        colAttr.needsUpdate = true;
      }
    }
  }, [theme, hasViolations, meshDiff]);

  // Reactive display mode toggles
  useEffect(() => {
    const ctx = sceneCtxRef.current;
    if (!ctx) return;

    if (ctx.headSolid) {
      const mat = ctx.headSolid.material as THREE.MeshPhysicalMaterial;
      const useHeatmap = mode === "heatmap_overlay" || mode === "heatmap";
      mat.vertexColors = useHeatmap;
      mat.color.setHex(useHeatmap ? 0xffffff : theme.three.headNeutral);
      mat.needsUpdate = true;
      ctx.headSolid.visible = mode !== "base";
    }
    if (ctx.headWire) {
      ctx.headWire.visible = showWire && mode !== "base";
    }
    if (ctx.baseSolid) {
      const mat = ctx.baseSolid.material as THREE.MeshPhysicalMaterial;
      mat.opacity = mode === "base" ? 0.96 : baseOpacity;
      mat.transparent = mode !== "base";
      mat.depthWrite = mode === "base";
      mat.needsUpdate = true;
      ctx.baseSolid.visible = mode === "base" || mode === "split";
    }
    if (ctx.baseWire) {
      ctx.baseWire.visible =
        mode === "heatmap_overlay" || mode === "overlay" || (mode === "base" && showWire);
    }
    if (ctx.legalityLines) {
      ctx.legalityLines.visible = showLegalityBox;
    }
    if (ctx.gridHelper) {
      ctx.gridHelper.visible = showGrid;
    }
    ctx.controls.autoRotate = autoRotate;
    ctx.controls.autoRotateSpeed = 1.2;
  }, [
    mode,
    showWire,
    showLegalityBox,
    showGrid,
    autoRotate,
    baseOpacity,
    baseMesh,
    headMesh,
    theme,
  ]);

  useEffect(() => {
    const ctx = sceneCtxRef.current;
    const el = mountRef.current;
    if (!ctx || !el) return;
    const t = setTimeout(() => {
      const w = el.clientWidth || 760;
      const h = el.clientHeight || 560;
      ctx.camera.aspect = w / Math.max(h, 1);
      ctx.camera.updateProjectionMatrix();
      ctx.renderer.setSize(w, h);
    }, 30);
    return () => clearTimeout(t);
  }, [expanded]);

  const modeButtons: Array<{ id: DisplayMode; label: string }> = [
    { id: "heatmap_overlay", label: "Heatmap + Base" },
    { id: "heatmap", label: "Heatmap" },
    { id: "overlay", label: "Wire overlay" },
    { id: "split", label: "Solid overlay" },
    { id: "base", label: "Base" },
    { id: "head", label: "Head" },
  ];

  const presets: Array<{ id: CameraPreset; label: string; keyHint: string }> = [
    { id: "iso", label: "Iso", keyHint: "1" },
    { id: "front", label: "Front", keyHint: "2" },
    { id: "side", label: "Side", keyHint: "3" },
    { id: "top", label: "Top", keyHint: "4" },
    { id: "rear", label: "Rear", keyHint: "5" },
  ];

  const meshControl = meshPaths && meshPaths.length > 1 && (
    <select aria-label="Mesh file" className="ref-select cad-file-select" value={meshPath}
      onChange={(event) => selectMesh?.(event.target.value)}>
      {meshPaths.map((path) => <option key={path}>{path}</option>)}
    </select>
  );

  if (!hasMesh) {
    return <div className="cad-viewport cad-viewport--empty">
      {meshControl && <div className="cad-empty-picker">{meshControl}</div>}
      <div className="cad-empty" role="status">
        {loading ? <span className="spinner" aria-hidden="true" /> : (
          <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" strokeWidth="1.45" aria-hidden="true">
            <path d="m12 3 8 4.5v9L12 21l-8-4.5v-9L12 3Zm0 9 8-4.5M12 12 4 7.5M12 12v9" strokeLinejoin="round" />
          </svg>
        )}
        <strong>{loading ? "Loading geometry…" : "No mesh preview"}</strong>
        {!loading && <span>
          {meshPath ? "This STL could not be decoded for preview." : "Select a snapshot with an STL file or run the geometry pipeline."}
        </span>}
      </div>
    </div>;
  }

  return (
    <div className={`cad-viewport ${expanded ? "cad-viewport--expanded" : ""}`}>
      <div
        ref={mountRef}
        className="cad-canvas-mount"
        tabIndex={0}
        aria-label="3D model. Use keys 1–5 for camera presets."
        onKeyDown={onViewportKeyDown}
        onPointerDown={(event) => event.currentTarget.focus({ preventScroll: true })}
        style={{
          opacity: loading ? 0.55 : 1,
          transition: "opacity 180ms ease",
        }}
      />

      {/* Structured 3-Row Flex HUD Overlay (Zero Collision Guarantee) */}
      <div className="cad-hud-layer">
        <div className="cad-hud-top">
          <div className="cad-specimen">
            {meshControl || <div className="cad-specimen-title" title={meshPath}>{meshPath}</div>}
            <div className="cad-specimen-meta">
              {activeMesh
                ? `${activeMesh.preview_triangle_count.toLocaleString()} tris${
                    activeMesh.decimated
                      ? ` / ${activeMesh.original_triangle_count.toLocaleString()} GEOM`
                      : ""
                    }${revisionLabel ? ` · ${revisionLabel}` : ""}`
                : "Select snapshots with an STL artifact"}
            </div>
            {loading && (
              <div style={{ marginTop: 6 }}>
                <span className="cad-loading-pill">
                  <span className="spinner" />
                  Decoding 3D mesh from GEOM cells…
                </span>
              </div>
            )}
            {webglError && (
              <div style={{ color: "var(--status-fail-ink)", fontSize: 12 }}>
                WebGL error: {webglError}
              </div>
            )}
          </div>

          <div className="cad-cam-controls">
            <div className="cad-seg-bar" role="group" aria-label="Camera orientation">
              {presets.map((p) => (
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
            <button type="button" className="btn btn-sm" onClick={onToggleExpand}>
              {expanded ? "Compact" : "Expand"}
            </button>
          </div>
        </div>

        <div className="cad-hud-bottom">
          <div className="cad-status-row">
            <div className="cad-probe-slot">
              {probe ? (
                <div className="cad-probe">
                  X {probe.x.toFixed(1)} · Y {probe.y.toFixed(1)} · Z {probe.z.toFixed(1)} mm
                  {probe.devMm !== null && (
                    <span
                      style={{
                        marginLeft: 10,
                        fontWeight: 600,
                        color:
                          probe.devMm > maxDevMm * 0.5
                            ? "var(--status-fail-ink)"
                            : "var(--status-pass-ink)",
                      }}
                    >
                      Δ {probe.devMm.toFixed(2)} mm
                    </span>
                  )}
                </div>
              ) : (
                <div className="cad-hint">
                  Orbit: drag · Pan: right-drag · Zoom: scroll · Probe: hover model
                </div>
              )}
            </div>

            {(mode === "heatmap_overlay" || mode === "heatmap") && meshDiff && (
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
              </div>
            )}
          </div>

          {!webglError && <div className="cad-dock" role="toolbar" aria-label="3D display controls">
            {hasBoth && <div className="cad-mode-options">
              {modeButtons.filter(({ id }) => meshDiff || !id.startsWith("heatmap")).map((b) => (
                <button
                  key={b.id}
                  type="button"
                  className={`cad-seg-btn ${mode === b.id ? "is-active" : ""}`}
                  aria-pressed={mode === b.id}
                  onClick={() => setMode(b.id)}
                >
                  {b.label}
                </button>
              ))}
            </div>}

            {mode === "split" && (
              <>
                <span className="cad-dock-divider" />
                <label className="cad-opacity-wrap">
                  <span>Base opacity</span>
                  <input
                    type="range"
                    min={0.1}
                    max={0.95}
                    step={0.05}
                    value={baseOpacity}
                    onChange={(e) => setBaseOpacity(Number(e.target.value))}
                  />
                </label>
              </>
            )}

            {hasBoth && <span className="cad-dock-divider" />}

            <div style={{ display: "inline-flex", gap: 2 }}>
              <button
                type="button"
                title="Wireframe (W)"
                aria-pressed={showWire}
                className={`cad-seg-btn ${showWire ? "is-active" : ""}`}
                onClick={() => setShowWire((v) => !v)}
              >
                Wire
              </button>
              {geometryCheck && (
                <button
                  type="button"
                  title="Legality box (L)"
                  aria-pressed={showLegalityBox}
                  className={`cad-seg-btn ${showLegalityBox ? "is-active" : ""}`}
                  onClick={() => setShowLegalityBox((v) => !v)}
                >
                  Legality
                </button>
              )}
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
                aria-pressed={autoRotate}
                className={`cad-seg-btn ${autoRotate ? "is-active" : ""}`}
                onClick={() => setAutoRotate((v) => !v)}
              >
                Spin
              </button>
            </div>
          </div>}
        </div>
      </div>
    </div>
  );
};
