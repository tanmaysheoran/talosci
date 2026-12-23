import { useEffect, useRef, useState } from "react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import type { ThemeSpec } from "../../themes";
import {
  sourceColorRgb,
  type MeshMergePreviewPayload,
  type MeshMergeRegion,
  type MeshPreviewSide,
} from "./meshMergeTypes";

interface MeshMergeViewportProps {
  payload: MeshMergePreviewPayload | null;
  side: MeshPreviewSide;
  loading: boolean;
  error: string | null;
  selectedRegion: MeshMergeRegion | null;
  theme: ThemeSpec;
  onSelectSide: (side: MeshPreviewSide) => void;
  hasResultCandidate: boolean;
}

function buildGeometry(payload: MeshMergePreviewPayload): THREE.BufferGeometry {
  const triCount = Math.floor(payload.indices.length / 3);
  const pos = new Float32Array(triCount * 9);
  const colors = new Float32Array(triCount * 9);
  for (let t = 0; t < triCount; t += 1) {
    const i0 = payload.indices[t * 3];
    const i1 = payload.indices[t * 3 + 1];
    const i2 = payload.indices[t * 3 + 2];
    const verts = [i0, i1, i2];
    const [r, g, b] = sourceColorRgb(payload.region_sources?.[payload.face_region_indices[t]] ?? 0);
    for (let k = 0; k < 3; k += 1) {
      const vi = verts[k] * 3;
      const out = (t * 3 + k) * 3;
      pos[out] = payload.positions[vi] ?? 0;
      pos[out + 1] = payload.positions[vi + 1] ?? 0;
      pos[out + 2] = payload.positions[vi + 2] ?? 0;
      colors[out] = r;
      colors[out + 1] = g;
      colors[out + 2] = b;
    }
  }
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.BufferAttribute(pos, 3));
  geometry.setAttribute("color", new THREE.BufferAttribute(colors, 3));
  geometry.computeVertexNormals();
  return geometry;
}

function fitCameraToBounds(
  camera: THREE.PerspectiveCamera,
  controls: OrbitControls,
  bounds: [[number, number, number], [number, number, number]],
): void {
  const min = new THREE.Vector3(...bounds[0]);
  const max = new THREE.Vector3(...bounds[1]);
  const center = min.clone().add(max).multiplyScalar(0.5);
  const size = max.clone().sub(min);
  const radius = Math.max(size.length() * 0.6, 0.5);
  controls.target.copy(center);
  camera.position.set(center.x + radius * 1.4, center.y + radius * 1.1, center.z + radius * 1.4);
  camera.near = Math.max(radius / 500, 1e-4);
  camera.far = Math.max(radius * 50, 100);
  camera.updateProjectionMatrix();
  controls.update();
}

export function MeshMergeViewport({
  payload,
  side,
  loading,
  error,
  selectedRegion,
  theme,
  onSelectSide,
  hasResultCandidate,
}: MeshMergeViewportProps) {
  const hostRef = useRef<HTMLDivElement | null>(null);
  const cameraRef = useRef<THREE.PerspectiveCamera | null>(null);
  const controlsRef = useRef<OrbitControls | null>(null);
  const sceneRef = useRef<THREE.Scene | null>(null);
  const groupRef = useRef<THREE.Group | null>(null);
  const fittedRef = useRef(false);
  const [webglFailed, setWebglFailed] = useState(false);

  useEffect(() => {
    const el = hostRef.current;
    if (!el || webglFailed) return;
    let renderer: THREE.WebGLRenderer;
    try {
      renderer = new THREE.WebGLRenderer({ antialias: true, alpha: false });
    } catch {
      setWebglFailed(true);
      return;
    }
    const width = Math.max(el.clientWidth, 320);
    const height = Math.max(el.clientHeight, 260);
    renderer.setSize(width, height);
    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    renderer.setClearColor(new THREE.Color(theme.three.clearHex));
    el.replaceChildren(renderer.domElement);

    const scene = new THREE.Scene();
    const camera = new THREE.PerspectiveCamera(42, width / height, 0.01, 1000);
    const controls = new OrbitControls(camera, renderer.domElement);
    controls.enableDamping = true;
    const ambient = new THREE.AmbientLight(0xffffff, 0.72);
    const keyLight = new THREE.DirectionalLight(0xffffff, 0.9);
    keyLight.position.set(10, 12, 10);
    scene.add(ambient, keyLight);
    const group = new THREE.Group();
    scene.add(group);

    sceneRef.current = scene;
    cameraRef.current = camera;
    controlsRef.current = controls;
    groupRef.current = group;

    let raf = 0;
    const animate = () => {
      raf = window.requestAnimationFrame(animate);
      controls.update();
      renderer.render(scene, camera);
    };
    animate();

    return () => {
      window.cancelAnimationFrame(raf);
      controls.dispose();
      renderer.dispose();
      fittedRef.current = false;
      el.replaceChildren();
    };
  }, [theme.three.clearHex, webglFailed]);

  useEffect(() => {
    const group = groupRef.current;
    const camera = cameraRef.current;
    const controls = controlsRef.current;
    if (!group || !camera || !controls) return;
    if (!payload || payload.indices.length === 0) return;

    const geom = buildGeometry(payload);
    const mat = new THREE.MeshStandardMaterial({
      vertexColors: true,
      roughness: 0.65,
      metalness: 0.08,
      side: THREE.DoubleSide,
    });
    const mesh = new THREE.Mesh(geom, mat);
    const wire = new THREE.LineSegments(
      new THREE.EdgesGeometry(geom, 24),
      new THREE.LineBasicMaterial({ color: 0x0f172a, opacity: 0.35, transparent: true }),
    );
    group.add(mesh, wire);

    if (selectedRegion) {
      const box = new THREE.Box3(
        new THREE.Vector3(...selectedRegion.bounds[0]),
        new THREE.Vector3(...selectedRegion.bounds[1]),
      );
      group.add(new THREE.Box3Helper(box, 0xf59e0b));
      fitCameraToBounds(camera, controls, selectedRegion.bounds);
    } else if (!fittedRef.current) {
      fitCameraToBounds(camera, controls, payload.bounds);
      fittedRef.current = true;
    }
    return () => {
      for (const child of group.children) {
        if (child instanceof THREE.Mesh || child instanceof THREE.LineSegments) {
          child.geometry.dispose();
          const materials = Array.isArray(child.material) ? child.material : [child.material];
          materials.forEach((material) => material.dispose());
        }
      }
      group.clear();
    };
  }, [payload, selectedRegion, theme.three.clearHex, webglFailed]);

  const sides: MeshPreviewSide[] = ["base", "ours", "theirs", "result"];
  return (
    <div className="mesh-viewport-panel">
      <div className="mesh-viewport-bar">
        <div className="cad-seg-bar" role="tablist" aria-label="Mesh preview side">
          {sides.map((opt) => (
            <button
              key={opt}
              type="button"
              role="tab"
              aria-selected={side === opt}
              disabled={opt === "result" && !hasResultCandidate}
              className={`cad-seg-btn ${side === opt ? "is-active" : ""}`}
              onClick={() => onSelectSide(opt)}
            >
              {opt}
            </button>
          ))}
        </div>
        <div className="mesh-legend" aria-label="Region influence legend">
          <span className="mesh-legend-item"><span className="mesh-swatch mesh-swatch-ours" />Ours</span>
          <span className="mesh-legend-item"><span className="mesh-swatch mesh-swatch-theirs" />Theirs</span>
          <span className="mesh-legend-item"><span className="mesh-swatch mesh-swatch-conflict" />Unresolved</span>
          <span className="mesh-legend-item"><span className="mesh-swatch mesh-swatch-base" />Other</span>
        </div>
      </div>

      {payload && (
        <div className="mesh-preview-meta mono">
          <span>
            Displayed: {payload.displayed_triangle_count.toLocaleString()} / {payload.exact_triangle_count.toLocaleString()} tris
            {" · "}
            {payload.displayed_face_count.toLocaleString()} / {payload.exact_face_count.toLocaleString()} faces
          </span>
          {payload.truncated && (
            <span className="pill pill-warn">Sampled preview — validation runs on full exact mesh</span>
          )}
        </div>
      )}

      {loading && <p className="muted">Loading mesh preview…</p>}
      {error && (
        <div className="mesh-fallback-box" role="status">
          <strong>3D preview unavailable for {side}:</strong> {error}
          <p className="muted">Use the region table below to inspect and resolve edits.</p>
        </div>
      )}
      {!webglFailed && <div hidden={Boolean(error)} ref={hostRef} className="mesh-viewport-canvas" />}
      {!error && webglFailed && payload && (
        <div className="mesh-fallback-box">
          <strong>WebGL unavailable — tabular geometry summary ({side})</strong>
          <p className="mono">
            Exact faces: {payload.exact_face_count.toLocaleString()} · Exact triangles: {payload.exact_triangle_count.toLocaleString()}
          </p>
        </div>
      )}
    </div>
  );
}
