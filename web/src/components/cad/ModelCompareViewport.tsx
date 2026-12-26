import { useComparisonScene } from "./useComparisonScene";
import { useComparisonDisplay } from "./useComparisonDisplay";
import { useComparisonGeometry } from "./useComparisonGeometry";
import { useViewportControls } from "./useViewportControls";
import React,{ useCallback,useEffect,useRef,useState } from "react";
import * as THREE from "three";
import type { PreviewControl } from "../../core/useMeshPreview";
import type { ThemeSpec } from "../../themes";
import type { MeshGeomDiff,PreviewMeshData } from "../../types";
import { MenuButton } from "../ui/Menu";
import { CameraBar } from "./CameraBar";
import { DeviationLegend } from "./Legends";
import { EmptyViewport,PreviewDetailControl,PreviewProgress,SurfaceColorControl,type SurfaceColor } from "./PreviewControls";
import { comparisonPane,type CompareSceneCtx,type ProbeInfo } from "./three/comparison";
import { animateCameraTo,raycastMesh } from "./three/studio";
import { presetPosition,type CameraPreset } from "./three/views";
import { COMMAND_KEYS } from "./viewportKeys";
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

  const zoomToChange = useCallback(() => {
    const ctx = ctxRef.current;
    if (!ctx || !meshDiff?.change_bbox_min || !meshDiff?.change_bbox_max) return;
    const change = new THREE.Box3(
      new THREE.Vector3(...meshDiff.change_bbox_min),
      new THREE.Vector3(...meshDiff.change_bbox_max),
    );
    animateCameraTo(ctx, presetPosition(activePreset, ctx, change), change.getCenter(new THREE.Vector3()));
  }, [activePreset, meshDiff]);

  const { look, onKeyDown, viewMenu } = useViewportControls({
    mountRef,
    ctxRef,
    enabled: hasAny && !webglError,
    onPreset: setActivePreset,
    toggles: [
      { id: "wireframe", label: "Wireframe", checked: showWire, hint: COMMAND_KEYS.wireframe, onToggle: () => setShowWire((v) => !v) },
      { id: "grid", label: "Grid", checked: showGrid, hint: COMMAND_KEYS.grid, onToggle: () => setShowGrid((v) => !v) },
    ],
    actions: canZoomToChange ? [{ id: "change", label: "Zoom to change", onSelect: zoomToChange }] : [],
    coordinates: { scale: 1, unit: "mm" },
    surfaceAt: (point) => {
      const ctx = ctxRef.current;
      if (!ctx) return null;
      const { model, rect } = comparisonPane(point.clientX, ctx.renderer.domElement.getBoundingClientRect(), {
        mode: effectiveMode, hasBase, hasHead, swipe, onion: onion / 100,
      });
      const surface = model === "base" ? ctx.baseSolid : ctx.headSolid;
      const hit = surface && raycastMesh(point, rect, ctx.camera, surface);
      return hit ? hit.point.toArray() : null;
    },
  });

  useComparisonScene({
    mountRef,
    setWebglError,
    theme,
    ctxRef,
    setProbe,
    modeRef,
    moveCameraToPreset: look,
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
        aria-label="3D model comparison"
        onKeyDown={onKeyDown}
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
            <CameraBar active={activePreset} disabled={Boolean(webglError)} onSelect={look} />
            {!webglError && <MenuButton label="View menu" build={viewMenu} />}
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

            {effectiveMode === "diff" && meshDiff && <DeviationLegend diff={meshDiff} note="Deviation magnitude" />}
          </div>

          {!webglError && (
            <div className="mc-footer-bar" role="toolbar" aria-label="Model comparison controls">
              <div className="mc-footer-controls">
                <button
                  type="button"
                  title="Wireframe (Z)"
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
