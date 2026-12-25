import { useCadScene } from "./useCadScene";
import { useCadGeometry } from "./useCadGeometry";
import { useCadDisplay } from "./useCadDisplay";
import React,{ useCallback,useMemo,useRef,useState } from "react";
import * as THREE from "three";
import { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import { describePreview } from "../../core/previewTiers";
import type { PreviewControl } from "../../core/useMeshPreview";
import type { ThemeSpec } from "../../themes";
import type {
GeometryCheckReport,
MeshGeomDiff,
PreviewMeshData,
SurfaceFieldBundle,
} from "../../types";
import { EmptyViewport,PreviewDetailControl,PreviewProgress,SurfaceColorControl,type SurfaceColor } from "./PreviewControls";
import { mergeLimits,type FieldPalette } from "./three/meshGeometry";
import {
  animateCameraTo,
  handleViewportKey,
  presetPosition,
  type CameraPreset,
} from "./three/studio";
import "./Viewport3D.css";

export type DisplayMode = "heatmap_overlay" | "heatmap" | "overlay" | "split" | "head" | "base";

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
  onOpenCompare?: () => void;
  initialMode?: DisplayMode;
  meshPaths?: string[];
  selectMesh?: (path: string) => void;
  surfaceField?: SurfaceFieldBundle | null;
  pins?: Array<{ id: string | number; label: string; point_mm: [number, number, number] }>;
  onPinPoint?: (point: [number, number, number]) => void;
  theme: ThemeSpec;
  /** The camera is kept while this identifies the same model. Without it, every geometry change resets the camera. */
  viewKey?: string;
  preview?: PreviewControl;
  loadError?: string | null;
  onRetryLoad?: () => void;
  /** Unit shown after coordinates. Defaults to the surface field's unit, then mm. */
  lengthUnit?: string;
  /** Display scale already applied to the geometry. Coordinates are divided by it before they are shown. */
  coordinateScale?: number;
}

function formatLimit(value: number | null): string {
  return value === null ? "—" : value.toFixed(2);
}

export interface ProbeInfo {
  x: number;
  y: number;
  z: number;
  devMm: number | null;
  fieldVal?: number | null;
  onField?: boolean;
  fieldLabel?: string;
  fieldUnit?: string;
}

export interface CadScene {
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
    fieldSurfaceMesh: THREE.Mesh | null;
    fieldSurfaceValues: Float32Array | null;
    fieldSliceMeshes: THREE.Mesh[];
    legalityLines: THREE.LineSegments[];
    gridHelper: THREE.GridHelper | null;
    probeMarker: THREE.Mesh;
    headVertexDevs: Float32Array | null;
    headHeatColors: THREE.BufferAttribute | null;
    headSourceColors: THREE.BufferAttribute | null;
    baseSourceColors: THREE.BufferAttribute | null;
    framedKey: string | null;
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
  onOpenCompare,
  initialMode = "heatmap_overlay",
  meshPaths,
  selectMesh,
  surfaceField = null,
  pins,
  onPinPoint,
  theme,
  viewKey,
  preview,
  loadError,
  onRetryLoad,
  lengthUnit,
  coordinateScale = 1,
}) => {
  const mountRef = useRef<HTMLDivElement | null>(null);
  const [preferredMode, setMode] = useState<DisplayMode>(initialMode);
  const [activePreset, setActivePreset] = useState<CameraPreset>("iso");
  const [surfaceColor, setSurfaceColor] = useState<SurfaceColor>("source");
  const [showWire, setShowWire] = useState(false);
  const [showLegalityBox, setShowLegalityBox] = useState(true);
  const [showGrid, setShowGrid] = useState(true);
  const [showSlices, setShowSlices] = useState(true);
  const [autoRotate, setAutoRotate] = useState(false);
  const [baseOpacity, setBaseOpacity] = useState(0.42);
  const [probe, setProbe] = useState<ProbeInfo | null>(null);
  const [webglError, setWebglError] = useState<string | null>(null);

  const availableFields = useMemo(() => {
    const map = new Map<string, { label: string; unit: string; min: number | null; max: number | null }>();
    const sources = [
      ...(surfaceField?.surface ? [surfaceField.surface] : []),
      ...(surfaceField?.slices ?? []),
    ];
    for (const src of sources) {
      for (const [k, f] of Object.entries(src.fields || {})) {
        map.set(k, { label: f.label, unit: f.unit, ...mergeLimits(map.get(k) ?? f, f) });
      }
    }
    return map;
  }, [surfaceField]);

  const fieldKeys = useMemo(() => Array.from(availableFields.keys()), [availableFields]);
  const [selectedField, setSelectedField] = useState<string>("cp");
  const activeFieldKey = fieldKeys.includes(selectedField) ? selectedField : (fieldKeys[0] ?? "");
  const activeFieldMeta = activeFieldKey ? availableFields.get(activeFieldKey) ?? null : null;
  const fieldPalette: FieldPalette =
    activeFieldKey === "u_mag_ms" || activeFieldKey === "wss_pa" ? "viridis" : "diverging";

  const onPinPointRef = useRef(onPinPoint);
  onPinPointRef.current = onPinPoint;
  const activeFieldMetaRef = useRef(activeFieldMeta);
  activeFieldMetaRef.current = activeFieldMeta;

  const sceneCtxRef = useRef<CadScene | null>(null);

  const hasSurfaceField = Boolean(
    surfaceField && (surfaceField.surface || (surfaceField.slices && surfaceField.slices.length > 0)),
  );
  const activeMesh = headMesh ?? baseMesh;
  const hasMesh = activeMesh !== null || hasSurfaceField;
  const hasBoth = Boolean(headMesh && baseMesh);
  const revisionLabel = hasBoth ? `${baseLabel} → ${headLabel}` : headMesh ? headLabel : baseLabel;
  const mode: DisplayMode = hasBoth
    ? (!meshDiff && preferredMode.startsWith("heatmap") ? "overlay" : preferredMode)
    : headMesh ? "head" : "base";
  const maxDevMm = meshDiff?.max_dev_mm ?? 0;
  const coordinate = (value: number) => (value / coordinateScale).toFixed(coordinateScale > 1 ? 4 : 1);
  const offerSourceColors = (mode === "head" && Boolean(headMesh?.vertex_colors?.length))
    || (mode === "base" && Boolean(baseMesh?.vertex_colors?.length));
  const hasViolations = (geometryCheck?.violations?.length ?? 0) > 0;

  const moveCameraToPreset = useCallback((preset: CameraPreset) => {
    const ctx = sceneCtxRef.current;
    if (!ctx) return;
    setActivePreset(preset);
    animateCameraTo(ctx, presetPosition(preset, ctx), ctx.center.clone());
  }, []);

  function onViewportKeyDown(event: React.KeyboardEvent<HTMLDivElement>) {
    handleViewportKey(event, {
      movePreset: moveCameraToPreset,
      toggleWire: () => setShowWire((v) => !v),
      toggleGrid: () => setShowGrid((v) => !v),
      toggleLegality: geometryCheck ? () => setShowLegalityBox((v) => !v) : undefined,
    });
  }

  useCadScene({
    mountRef,
    setWebglError,
    theme,
    sceneCtxRef,
    setProbe,
    activeFieldMetaRef,
    onPinPointRef,
    moveCameraToPreset,
    hasMesh,
  });

  useCadGeometry({
    sceneCtxRef,
    surfaceField,
    activeFieldKey,
    fieldPalette,
    showSlices,
    headMesh,
    baseMesh,
    meshDiff,
    theme,
    baseOpacity,
    geometryCheck,
    hasViolations,
    pins,
    viewKey,
    setActivePreset,
  });

  useCadDisplay({
    sceneCtxRef,
    theme,
    hasViolations,
    meshDiff,
    mode,
    showSourceColors: surfaceColor === "source",
    showWire,
    baseOpacity,
    showLegalityBox,
    showSlices,
    showGrid,
    autoRotate,
    baseMesh,
    headMesh,
    surfaceField,
    activeFieldKey,
    geometryCheck,
    pins,
    mountRef,
    expanded,
  });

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
      <EmptyViewport loading={loading} meshPath={meshPath} error={loadError} onRetry={onRetryLoad} />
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

      <div className="cad-hud-layer">
        <div className="cad-hud-top">
          <div className="cad-specimen">
            {meshControl || <div className="cad-specimen-title" title={meshPath}>{meshPath}</div>}
            <div className="cad-specimen-meta" role="status">
              {activeMesh
                ? `${describePreview(activeMesh)}${revisionLabel ? ` · ${revisionLabel}` : ""}`
                : "Select snapshots with an STL artifact"}
            </div>
            {preview && <PreviewProgress control={preview} />}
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
            {onOpenCompare && hasBoth && (
              <button type="button" className="btn btn-sm" onClick={onOpenCompare}>
                Compare models
              </button>
            )}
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
                  X {coordinate(probe.x)} · Y {coordinate(probe.y)} · Z {coordinate(probe.z)}{" "}
                  {lengthUnit || surfaceField?.units || "mm"}
                  {probe.onField && (
                    <span className="cad-probe-field">
                      {probe.fieldLabel || activeFieldKey}:{" "}
                      {typeof probe.fieldVal === "number" ? `${probe.fieldVal.toFixed(3)} ${probe.fieldUnit || ""}` : "no data"}
                    </span>
                  )}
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

            {hasSurfaceField && activeFieldMeta && (
              <div className="cad-legend">
                <div className="cad-legend-title">
                  <span>{activeFieldMeta.label}</span>
                  <span className="mono">{activeFieldMeta.unit}</span>
                </div>
                <div className={`cad-legend-bar cad-legend-bar--${fieldPalette}`} />
                <div className="cad-legend-ticks">
                  <span>{formatLimit(activeFieldMeta.min)}</span>
                  {activeFieldMeta.min !== null && activeFieldMeta.max !== null && (
                    <span>{((activeFieldMeta.min + activeFieldMeta.max) * 0.5).toFixed(2)}</span>
                  )}
                  <span>{formatLimit(activeFieldMeta.max)}</span>
                </div>
              </div>
            )}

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
            {hasSurfaceField && fieldKeys.length > 0 && (
              <>
                <div className="cad-mode-options" role="group" aria-label="CFD field">
                  {fieldKeys.map((k) => {
                    const meta = availableFields.get(k);
                    return (
                      <button
                        key={k}
                        type="button"
                        className={`cad-seg-btn ${activeFieldKey === k ? "is-active" : ""}`}
                        aria-pressed={activeFieldKey === k}
                        onClick={() => setSelectedField(k)}
                      >
                        {meta ? meta.label.split(" ")[0] : k}
                      </button>
                    );
                  })}
                  {(surfaceField?.slices?.length ?? 0) > 0 && (
                    <button
                      type="button"
                      className={`cad-seg-btn ${showSlices ? "is-active" : ""}`}
                      aria-pressed={showSlices}
                      onClick={() => setShowSlices((v) => !v)}
                    >
                      Slices ({surfaceField?.slices?.length})
                    </button>
                  )}
                </div>
                <span className="cad-dock-divider" />
              </>
            )}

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

            {preview && <>
              <PreviewDetailControl control={preview} />
              <span className="cad-dock-divider" />
            </>}
            {offerSourceColors && <>
              <SurfaceColorControl value={surfaceColor} onChange={setSurfaceColor} />
              <span className="cad-dock-divider" />
            </>}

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
