import { useComparisonScene } from "./useComparisonScene";
import { useComparisonGeometry } from "./useComparisonGeometry";
import React,{ useCallback,useEffect,useRef,useState } from "react";
import * as THREE from "three";
import type { ThemeSpec } from "../../themes";
import type { MeshGeomDiff,PreviewMeshData } from "../../types";
import {
  animateCameraTo,
  createStudioGrid,
  handleViewportKey,
  presetPosition,
  updateStudioLights,
  type CameraPreset,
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

import type { ProbeInfo,CompareSceneCtx } from "./three/comparison";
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
    if (ctx) animateCameraTo(ctx, endPos, endTarget);
  }, []);

  const moveCameraToPreset = useCallback(
    (preset: CameraPreset) => {
      const ctx = ctxRef.current;
      if (!ctx) return;
      setActivePreset(preset);
      animateCamera(presetPosition(preset, ctx.center, ctx.radius), ctx.center.clone());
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
    handleViewportKey(event, {
      movePreset: moveCameraToPreset,
      toggleWire: () => setShowWire((v) => !v),
      toggleGrid: () => setShowGrid((v) => !v),
    });
  }

  useComparisonScene({
    mountRef,
    setWebglError,
    theme,
    ctxRef,
    setProbe,
    modeRef,
    moveCameraToPreset,
    hasBothRef,
    hasHeadRef,
    swipeRef,
    onionRef,
    hasAny,
  });

  useComparisonGeometry({
    ctxRef,
    baseMesh,
    theme,
    headMesh,
    meshDiff,
    setActivePreset,
  });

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
