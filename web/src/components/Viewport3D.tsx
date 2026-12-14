import React, { useEffect, useMemo, useRef, useState } from "react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import type { GeometryCheckReport, MeshGeomDiff, PreviewMeshData } from "../types";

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
}

interface ProbeInfo {
  x: number;
  y: number;
  z: number;
  devMm: number | null;
}

function deviationToRgb(tRaw: number): [number, number, number] {
  const t = Math.max(0, Math.min(1, tRaw));
  if (t <= 0.002) {
    // Unchanged geometry: clean cool titanium slate
    return [0.24, 0.31, 0.4];
  }
  const stops: Array<[number, [number, number, number]]> = [
    [0.0, [0.06, 0.45, 0.72]], // cool cyan-blue
    [0.28, [0.06, 0.72, 0.51]], // emerald
    [0.62, [0.96, 0.62, 0.04]], // amber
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
  computeHeatmap: boolean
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

    // Fast quantized set of Base vertices so identical/unchanged regions stay cleanly 0.0 mm
    const baseVertSet = new Set<string>();
    if (baseMeshForCompare && baseMeshForCompare.positions.length > 0) {
      const bp = baseMeshForCompare.positions;
      for (let i = 0; i < bp.length; i += 3) {
        const kx = Math.round(bp[i] * 20);
        const ky = Math.round(bp[i + 1] * 20);
        const kz = Math.round(bp[i + 2] * 20);
        baseVertSet.add(`${kx},${ky},${kz}`);
      }
    }

    // Build 3D spatial hash grid over Rust Hausdorff heatmap_samples for O(1) lookup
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
      const gx = Math.floor(pt[0] * invCell);
      const gy = Math.floor(pt[1] * invCell);
      const gz = Math.floor(pt[2] * invCell);
      const key = `${gx},${gy},${gz}`;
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
            // Wider stride fallback if sparse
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
      const [r, g, b] = deviationToRgb(dev / maxDev);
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
}) => {
  const mountRef = useRef<HTMLDivElement | null>(null);
  const [mode, setMode] = useState<DisplayMode>("heatmap_overlay");
  const [showWire, setShowWire] = useState(false);
  const [showLegalityBox, setShowLegalityBox] = useState(true);
  const [showGrid, setShowGrid] = useState(true);
  const [autoRotate, setAutoRotate] = useState(false);
  const [expanded, setExpanded] = useState(false);
  const [baseOpacity, setBaseOpacity] = useState(0.45);
  const [probe, setProbe] = useState<ProbeInfo | null>(null);
  const [webglError, setWebglError] = useState<string | null>(null);

  // Refs to live Three.js objects for instant reactive toggles without recreating WebGL context
  const sceneCtxRef = useRef<{
    renderer: THREE.WebGLRenderer;
    scene: THREE.Scene;
    camera: THREE.PerspectiveCamera;
    controls: OrbitControls;
    rootGroup: THREE.Group;
    headSolid: THREE.Mesh | null;
    headWire: THREE.Mesh | null;
    baseSolid: THREE.Mesh | null;
    baseWire: THREE.Mesh | null;
    legalityLines: THREE.LineSegments | null;
    gridHelper: THREE.GridHelper | null;
    probeMarker: THREE.Mesh;
    headVertexDevs: Float32Array | null;
    headIndices: Uint32Array | null;
    center: THREE.Vector3;
    radius: number;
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
  const maxDevMm = meshDiff?.max_dev_mm ?? 0;

  const hasViolations = (geometryCheck?.violations?.length ?? 0) > 0;

  const moveCameraToPreset = (preset: CameraPreset) => {
    const ctx = sceneCtxRef.current;
    if (!ctx) return;
    const { center, radius, camera, controls } = ctx;
    const dist = Math.max(radius * 2.35, 180);
    const endPos = center.clone();
    switch (preset) {
      case "iso":
        endPos.add(new THREE.Vector3(dist * 0.72, -dist * 0.85, dist * 0.42));
        break;
      case "front":
        endPos.add(new THREE.Vector3(-dist * 1.15, 0, dist * 0.08));
        break;
      case "rear":
        endPos.add(new THREE.Vector3(dist * 1.15, 0, dist * 0.08));
        break;
      case "side":
        endPos.add(new THREE.Vector3(0, -dist * 1.18, dist * 0.05));
        break;
      case "top":
        endPos.add(new THREE.Vector3(0.01, -0.01, dist * 1.25));
        break;
    }
    ctx.animTarget = {
      startPos: camera.position.clone(),
      endPos,
      startTarget: controls.target.clone(),
      endTarget: center.clone(),
      startTime: performance.now(),
      duration: 320,
    };
  };

  // Initialize WebGL scene once
  useEffect(() => {
    const container = mountRef.current;
    if (!container) return;

    let renderer: THREE.WebGLRenderer;
    try {
      renderer = new THREE.WebGLRenderer({
        antialias: true,
        alpha: true,
        powerPreference: "high-performance",
      });
    } catch (err) {
      setWebglError(err instanceof Error ? err.message : "WebGL unavailable");
      return;
    }

    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    renderer.setSize(container.clientWidth || 640, container.clientHeight || 500);
    renderer.toneMapping = THREE.ACESFilmicToneMapping;
    renderer.toneMappingExposure = 1.15;
    container.innerHTML = "";
    container.appendChild(renderer.domElement);

    const scene = new THREE.Scene();

    // Motorsport Z-up coordinate system (X=chord, Y=span, Z=height)
    const camera = new THREE.PerspectiveCamera(
      40,
      (container.clientWidth || 640) / Math.max(container.clientHeight || 500, 1),
      1,
      20000
    );
    camera.up.set(0, 0, 1);
    camera.position.set(600, -800, 450);

    const controls = new OrbitControls(camera, renderer.domElement);
    controls.enableDamping = true;
    controls.dampingFactor = 0.08;
    controls.rotateSpeed = 0.85;
    controls.panSpeed = 0.85;
    controls.zoomSpeed = 1.1;
    controls.maxDistance = 8000;
    controls.minDistance = 40;

    // 3-point automotive studio lighting
    const hemi = new THREE.HemisphereLight(0xdbeafe, 0x1e293b, 0.95);
    hemi.position.set(0, 0, 2000);
    scene.add(hemi);

    const keyLight = new THREE.DirectionalLight(0xffffff, 1.35);
    keyLight.position.set(900, -1100, 1400);
    scene.add(keyLight);

    const rimLight = new THREE.DirectionalLight(0x38bdf8, 0.7);
    rimLight.position.set(-1000, 900, 600);
    scene.add(rimLight);

    const underLight = new THREE.DirectionalLight(0x94a3b8, 0.45);
    underLight.position.set(200, 300, -900);
    scene.add(underLight);

    const rootGroup = new THREE.Group();
    scene.add(rootGroup);

    // 3D Hover Probe marker sphere
    const probeGeom = new THREE.SphereGeometry(5.5, 16, 16);
    const probeMat = new THREE.MeshBasicMaterial({ color: 0x38bdf8 });
    const probeMarker = new THREE.Mesh(probeGeom, probeMat);
    probeMarker.visible = false;
    scene.add(probeMarker);

    const ctx = {
      renderer,
      scene,
      camera,
      controls,
      rootGroup,
      headSolid: null as THREE.Mesh | null,
      headWire: null as THREE.Mesh | null,
      baseSolid: null as THREE.Mesh | null,
      baseWire: null as THREE.Mesh | null,
      legalityLines: null as THREE.LineSegments | null,
      gridHelper: null as THREE.GridHelper | null,
      probeMarker,
      headVertexDevs: null as Float32Array | null,
      headIndices: null as Uint32Array | null,
      center: new THREE.Vector3(200, 0, 700),
      radius: 600,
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

    // Immediately cancel camera preset interpolation if user grabs the 3D viewport
    const onControlStart = () => {
      ctx.animTarget = null;
    };
    controls.addEventListener("start", onControlStart);

    // Real-time 3D hover surface raycaster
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
        setProbe({
          x: hit.point.x,
          y: hit.point.y,
          z: hit.point.z,
          devMm,
        });
      } else {
        ctx.probeMarker.visible = false;
        setProbe(null);
      }
    };

    const onDblClick = () => {
      moveCameraToPreset("iso");
    };

    renderer.domElement.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("pointerup", onPointerUp);
    renderer.domElement.addEventListener("pointermove", onPointerMove);
    renderer.domElement.addEventListener("pointerleave", onPointerLeave);
    renderer.domElement.addEventListener("dblclick", onDblClick);

    // Resize observer for crisp fluid layout
    const ro = new ResizeObserver(() => {
      const w = container.clientWidth || 640;
      const h = container.clientHeight || 500;
      camera.aspect = w / Math.max(h, 1);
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
    rafId = requestAnimationFrame(renderLoop);

    return () => {
      cancelAnimationFrame(rafId);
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
  }, []);

  // Rebuild 3D geometries whenever meshes, meshDiff, or legalityBox change
  useEffect(() => {
    const ctx = sceneCtxRef.current;
    if (!ctx) return;

    // Dispose previous children in rootGroup
    while (ctx.rootGroup.children.length > 0) {
      const ch = ctx.rootGroup.children[0];
      ctx.rootGroup.remove(ch);
      if (ch instanceof THREE.Mesh || ch instanceof THREE.LineSegments) {
        ch.geometry.dispose();
        if (Array.isArray(ch.material)) {
          ch.material.forEach((m) => m.dispose());
        } else {
          ch.material.dispose();
        }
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
      const { geometry, vertexDevs } = buildBufferGeometry(headMesh, baseMesh, meshDiff, true);
      ctx.headVertexDevs = vertexDevs;
      ctx.headIndices = new Uint32Array(headMesh.indices);
      if (geometry.boundingBox) unionBox.union(geometry.boundingBox);

      const solidMat = new THREE.MeshStandardMaterial({
        vertexColors: true,
        roughness: 0.36,
        metalness: 0.22,
        side: THREE.DoubleSide,
      });
      const headSolid = new THREE.Mesh(geometry, solidMat);
      ctx.rootGroup.add(headSolid);
      ctx.headSolid = headSolid;

      const wireMat = new THREE.MeshBasicMaterial({
        color: 0x38bdf8,
        wireframe: true,
        transparent: true,
        opacity: 0.22,
      });
      const headWire = new THREE.Mesh(geometry.clone(), wireMat);
      ctx.rootGroup.add(headWire);
      ctx.headWire = headWire;
    }

    if (baseMesh && baseMesh.positions.length > 0) {
      const { geometry } = buildBufferGeometry(baseMesh, null, null, false);
      if (geometry.boundingBox) unionBox.union(geometry.boundingBox);

      const baseSolidMat = new THREE.MeshStandardMaterial({
        color: 0xf59e0b,
        roughness: 0.45,
        metalness: 0.15,
        transparent: true,
        opacity: baseOpacity,
        depthWrite: false,
        side: THREE.DoubleSide,
      });
      const baseSolid = new THREE.Mesh(geometry, baseSolidMat);
      ctx.rootGroup.add(baseSolid);
      ctx.baseSolid = baseSolid;

      const baseWireMat = new THREE.MeshBasicMaterial({
        color: 0x94a3b8,
        wireframe: true,
        transparent: true,
        opacity: 0.36,
      });
      const baseWire = new THREE.Mesh(geometry.clone(), baseWireMat);
      ctx.rootGroup.add(baseWire);
      ctx.baseWire = baseWire;
    }

    // FIA/FSAE 3D Legality Bounding Box wireframe cage
    if (geometryCheck?.legality_box_mm) {
      const box = geometryCheck.legality_box_mm;
      const sx = box.x[1] - box.x[0];
      const sy = box.y[1] - box.y[0];
      const sz = box.z[1] - box.z[0];
      const boxGeo = new THREE.BoxGeometry(sx, sy, sz);
      const edges = new THREE.EdgesGeometry(boxGeo);
      boxGeo.dispose();
      const lineMat = new THREE.LineBasicMaterial({
        color: hasViolations ? 0xef4444 : 0x10b981,
        transparent: true,
        opacity: 0.55,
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

    // Center + size + ground reference grid in XY plane (Z-up motorsport frame)
    if (!unionBox.isEmpty()) {
      const center = new THREE.Vector3();
      const size = new THREE.Vector3();
      unionBox.getCenter(center);
      unionBox.getSize(size);
      const radius = Math.max(size.length() * 0.5, 100);
      ctx.center = center;
      ctx.radius = radius;

      const gridSize = Math.ceil((radius * 3.4) / 100) * 100;
      const grid = new THREE.GridHelper(gridSize, 24, 0x334155, 0x172030);
      grid.rotation.x = Math.PI / 2;
      grid.position.set(center.x, center.y, unionBox.min.z - 25);
      ctx.rootGroup.add(grid);
      ctx.gridHelper = grid;

      // Subtle XYZ motorsport triad at lower-front corner
      const axes = new THREE.AxesHelper(radius * 0.35);
      axes.position.set(unionBox.min.x - 40, unionBox.min.y - 40, unionBox.min.z - 24);
      ctx.rootGroup.add(axes);

      // Frame camera cleanly in Iso view on initial mesh load
      const dist = Math.max(radius * 2.35, 180);
      ctx.camera.position.set(
        center.x + dist * 0.72,
        center.y - dist * 0.85,
        center.z + dist * 0.42
      );
      ctx.controls.target.copy(center);
      ctx.controls.update();
    }
  }, [baseMesh, headMesh, meshDiff, geometryCheck, hasViolations]);

  // Apply interactive visibility / shader mode changes instantly (zero geometry rebuild!)
  useEffect(() => {
    const ctx = sceneCtxRef.current;
    if (!ctx) return;

    if (ctx.headSolid) {
      const mat = ctx.headSolid.material as THREE.MeshStandardMaterial;
      const useHeatmap = mode === "heatmap_overlay" || mode === "heatmap";
      mat.vertexColors = useHeatmap;
      mat.color.setHex(useHeatmap ? 0xffffff : 0x38bdf8);
      mat.needsUpdate = true;
      ctx.headSolid.visible = mode !== "base";
    }
    if (ctx.headWire) {
      ctx.headWire.visible = showWire && mode !== "base";
    }
    if (ctx.baseSolid) {
      const mat = ctx.baseSolid.material as THREE.MeshStandardMaterial;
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
    ctx.controls.autoRotateSpeed = 1.4;
  }, [mode, showWire, showLegalityBox, showGrid, autoRotate, baseOpacity, baseMesh, headMesh]);

  // Trigger ResizeObserver cleanly on expand toggle
  useEffect(() => {
    const ctx = sceneCtxRef.current;
    const el = mountRef.current;
    if (!ctx || !el) return;
    const t = setTimeout(() => {
      const w = el.clientWidth || 640;
      const h = el.clientHeight || 500;
      ctx.camera.aspect = w / Math.max(h, 1);
      ctx.camera.updateProjectionMatrix();
      ctx.renderer.setSize(w, h);
    }, 30);
    return () => clearTimeout(t);
  }, [expanded]);

  const modeButtons: Array<{ id: DisplayMode; label: string }> = useMemo(
    () => [
      { id: "heatmap_overlay", label: "Heatmap + Base" },
      { id: "heatmap", label: "Heatmap" },
      { id: "overlay", label: "Solid + Ghost" },
      { id: "split", label: "Dual Solid" },
      { id: "base", label: "Base Only" },
      { id: "head", label: "Head Only" },
    ],
    []
  );

  const presets: Array<{ id: CameraPreset; label: string }> = [
    { id: "iso", label: "Iso" },
    { id: "front", label: "Front" },
    { id: "side", label: "Side" },
    { id: "top", label: "Top" },
    { id: "rear", label: "Rear" },
  ];

  return (
    <div className="card viewport-card">
      <div className="viewport-toolbar">
        <div className="toolbar-group">
          <span className="card-title" style={{ marginRight: 6 }}>
            3D WebGL CAD Diff
          </span>
          {modeButtons.map((b) => (
            <button
              key={b.id}
              type="button"
              className={`btn btn-xs ${mode === b.id ? "active" : ""}`}
              onClick={() => setMode(b.id)}
            >
              {b.label}
            </button>
          ))}
          {mode === "split" && (
            <label className="opacity-slider">
              <span>Base</span>
              <input
                type="range"
                min={0.1}
                max={0.95}
                step={0.05}
                value={baseOpacity}
                onChange={(e) => setBaseOpacity(Number(e.target.value))}
              />
            </label>
          )}
        </div>

        <div className="toolbar-group">
          {presets.map((p) => (
            <button
              key={p.id}
              type="button"
              className="btn btn-xs"
              onClick={() => moveCameraToPreset(p.id)}
            >
              {p.label}
            </button>
          ))}
          <button
            type="button"
            className={`btn btn-xs ${showWire ? "active" : ""}`}
            onClick={() => setShowWire((v) => !v)}
          >
            Wire
          </button>
          {geometryCheck && (
            <button
              type="button"
              className={`btn btn-xs ${showLegalityBox ? "active" : ""}`}
              onClick={() => setShowLegalityBox((v) => !v)}
            >
              Legality Box
            </button>
          )}
          <button
            type="button"
            className={`btn btn-xs ${showGrid ? "active" : ""}`}
            onClick={() => setShowGrid((v) => !v)}
          >
            Grid
          </button>
          <button
            type="button"
            className={`btn btn-xs ${autoRotate ? "active" : ""}`}
            onClick={() => setAutoRotate((v) => !v)}
          >
            Spin
          </button>
          <button
            type="button"
            className="btn btn-xs"
            onClick={() => setExpanded((v) => !v)}
          >
            {expanded ? "Compact" : "Expand"}
          </button>
        </div>
      </div>

      <div className={`viewport-stage ${expanded ? "expanded" : ""}`}>
        <div ref={mountRef} style={{ width: "100%", height: "100%" }} />

        {webglError && (
          <div className="viewport-hud-tl">
            <div className="hud-pill" style={{ color: "#fca5a5" }}>
              WebGL Error: {webglError}
            </div>
          </div>
        )}

        <div className="viewport-hud-tl">
          <div className="hud-pill mono">
            <strong style={{ color: "#f1f5f9" }}>{meshPath || "No STL artifact"}</strong>
            {activeMesh && (
              <span>
                {" "}
                · {activeMesh.preview_triangle_count.toLocaleString()} tris
                {activeMesh.decimated
                  ? ` (GEOM preview of ${activeMesh.original_triangle_count.toLocaleString()})`
                  : " (1:1 GEOM)"}
              </span>
            )}
          </div>
          <div className="hud-pill mono" style={{ fontSize: 11 }}>
            <span style={{ color: "#94a3b8" }}>Base:</span> {baseLabel} &nbsp;→&nbsp;
            <span style={{ color: "#38bdf8" }}>Head:</span> {headLabel}
            {meshDiff && (
              <span>
                {" "}
                ·{" "}
                <span style={{ color: "#10b981" }}>
                  {(meshDiff.cell_reuse_ratio * 100).toFixed(1)}% cells reused
                </span>
              </span>
            )}
          </div>
          {loading && (
            <div className="hud-pill" style={{ color: "#38bdf8" }}>
              Decoding mesh-cells-v1 GEOM cells…
            </div>
          )}
        </div>

        <div className="viewport-hud-bl">
          {probe ? (
            <div className="hud-pill mono" style={{ color: "#e2e8f0" }}>
              Probe X={probe.x.toFixed(1)} Y={probe.y.toFixed(1)} Z={probe.z.toFixed(1)} mm
              {probe.devMm !== null && (
                <span
                  style={{
                    marginLeft: 8,
                    color: probe.devMm > maxDevMm * 0.5 ? "#fca5a5" : "#6ee7b7",
                    fontWeight: 600,
                  }}
                >
                  Δ {probe.devMm.toFixed(2)} mm
                </span>
              )}
            </div>
          ) : (
            <div className="hud-pill" style={{ fontSize: 11 }}>
              Left-drag: Orbit · Right-drag: Pan · Scroll: Zoom · Double-click: Reset · Hover model: Probe Δ mm
            </div>
          )}
        </div>

        {(mode === "heatmap_overlay" || mode === "heatmap") && meshDiff && (
          <div className="viewport-hud-br">
            <div className="heatmap-legend mono">
              <div style={{ fontSize: 10.5, color: "#cbd5e1", fontWeight: 600 }}>
                Hausdorff Surface Deviation
              </div>
              <div className="heatmap-bar" />
              <div className="heatmap-ticks">
                <span>0.0 mm</span>
                <span>p95 {meshDiff.p95_dev_mm.toFixed(1)}</span>
                <span style={{ color: "#fca5a5" }}>max {meshDiff.max_dev_mm.toFixed(1)} mm</span>
              </div>
            </div>
          </div>
        )}
      </div>
    </div>
  );
};
