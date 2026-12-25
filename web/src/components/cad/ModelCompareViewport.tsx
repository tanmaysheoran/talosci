import { useComparisonScene } from "./useComparisonScene";
import { useComparisonDisplay } from "./useComparisonDisplay";
import { useComparisonGeometry } from "./useComparisonGeometry";
import React,{ useCallback,useEffect,useRef,useState } from "react";
import * as THREE from "three";
import type { PreviewControl } from "../../core/useMeshPreview";
import type { ThemeSpec } from "../../themes";
import type { MeshGeomDiff,PreviewMeshData } from "../../types";
import { EmptyViewport,PreviewDetailControl,PreviewProgress,SurfaceColorControl,type SurfaceColor } from "./PreviewControls";
import {
  animateCameraTo,
  handleViewportKey,
  presetPosition,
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
  viewKey?: string;
  preview?: PreviewControl;
  loadError?: string | null;
  onRetryLoad?: () => void;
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
  viewKey,
  preview,
  loadError,
  onRetryLoad,
}) => {
  const mountRef = useRef<HTMLDivElement | null>(null);
  const hudRef = useRef<HTMLDivElement | null>(null);
  const ctxRef = useRef<CompareSceneCtx | null>(null);

  const [activePreset, setActivePreset] = useState<CameraPreset>("iso");
  const [showWire, setShowWire] = useState(false);
  const [showGrid, setShowGrid] = useState(true);
  const [surfaceColor, setSurfaceColor] = useState<SurfaceColor>("source");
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
      animateCamera(presetPosition(preset, ctx), ctx.center.clone());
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
    const change = new THREE.Box3(new THREE.Vector3(...min), new THREE.Vector3(...max));
    const endPos = presetPosition(activePreset, ctx, change);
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
    viewKey,
    setActivePreset,
  });

  useComparisonDisplay({
    ctxRef,
    baseMesh,
    headMesh,
    meshDiff,
    theme,
    mode: effectiveMode,
    hasBoth,
    onion,
    showWire,
    showGrid,
    showSourceColors: surfaceColor === "source",
    setProbe,
  });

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
        <EmptyViewport loading={loading} meshPath={meshPath} error={loadError} onRetry={onRetryLoad} />
      </div>
    );
  }

  const maxDevMm = meshDiff?.max_dev_mm ?? 0;
  const anyDecimated = Boolean(baseMesh?.decimated || headMesh?.decimated);
  const offerSourceColors = Boolean(baseMesh?.vertex_colors?.length || headMesh?.vertex_colors?.length)
    && (effectiveMode === "side" || effectiveMode === "swipe");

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
                {offerSourceColors && <SurfaceColorControl value={surfaceColor} onChange={setSurfaceColor} />}
                {preview && <><span className="cad-dock-divider" /><PreviewDetailControl control={preview} /></>}
              </div>
              <div className="mc-footer-meta" role="status">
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
                <span>{anyDecimated ? "decimated preview" : "original"}</span>
                {preview && <PreviewProgress control={preview} />}
              </div>
            </div>
          )}
        </div>
      </div>
    </div>
  );
};
