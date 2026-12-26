import { useCadScene } from "./useCadScene";
import { useCadGeometry } from "./useCadGeometry";
import { useCadDisplay } from "./useCadDisplay";
import { useViewportControls } from "./useViewportControls";
import React,{ useMemo,useRef,useState } from "react";
import { describePreview } from "../../core/previewTiers";
import type { PreviewControl } from "../../core/useMeshPreview";
import type { ThemeSpec } from "../../themes";
import type {
GeometryCheckReport,
MeshGeomDiff,
PreviewMeshData,
SurfaceFieldBundle,
} from "../../types";
import { MenuButton } from "../ui/Menu";
import { CameraBar } from "./CameraBar";
import { DeviationLegend,FieldLegend } from "./Legends";
import { EmptyViewport,PreviewDetailControl,PreviewProgress,SurfaceColorControl,type SurfaceColor } from "./PreviewControls";
import { mergeLimits,type FieldPalette } from "./three/meshGeometry";
import { probedSurface,type CadScene,type ProbeInfo } from "./three/cadScene";
import { raycastMesh } from "./three/studio";
import type { CameraPreset } from "./three/views";
import { coordinateValues,type DisplayToggle } from "./viewMenu";
import { COMMAND_KEYS } from "./viewportKeys";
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
  const coordinates = { scale: coordinateScale, unit: lengthUnit || surfaceField?.units || "mm" };
  const offerSourceColors = (mode === "head" && Boolean(headMesh?.vertex_colors?.length))
    || (mode === "base" && Boolean(baseMesh?.vertex_colors?.length));
  const hasViolations = (geometryCheck?.violations?.length ?? 0) > 0;

  const toggles: DisplayToggle[] = [
    { id: "wireframe", label: "Wireframe", checked: showWire, hint: COMMAND_KEYS.wireframe, onToggle: () => setShowWire((v) => !v) },
    { id: "grid", label: "Grid", checked: showGrid, hint: COMMAND_KEYS.grid, onToggle: () => setShowGrid((v) => !v) },
    ...(geometryCheck
      ? [{ id: "legality", label: "Legality box", checked: showLegalityBox, hint: COMMAND_KEYS.legality, onToggle: () => setShowLegalityBox((v) => !v) }]
      : []),
    ...(surfaceField?.slices?.length
      ? [{ id: "slices", label: "Slices", checked: showSlices, onToggle: () => setShowSlices((v) => !v) }]
      : []),
    { id: "spin", label: "Spin", checked: autoRotate, onToggle: () => setAutoRotate((v) => !v) },
  ];

  const { look, onKeyDown, viewMenu } = useViewportControls({
    mountRef,
    ctxRef: sceneCtxRef,
    enabled: hasMesh && !webglError,
    onPreset: setActivePreset,
    onReset: () => setAutoRotate(false),
    toggles,
    coordinates,
    pin: onPinPoint,
    surfaceAt: (point) => {
      const ctx = sceneCtxRef.current;
      const surface = ctx && probedSurface(ctx);
      const hit = surface && raycastMesh(point, ctx.renderer.domElement.getBoundingClientRect(), ctx.camera, surface);
      return hit ? hit.point.toArray() : null;
    },
  });

  useCadScene({
    mountRef,
    setWebglError,
    theme,
    sceneCtxRef,
    setProbe,
    activeFieldMetaRef,
    onPinPointRef,
    moveCameraToPreset: look,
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
        aria-label="3D model"
        onKeyDown={onKeyDown}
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
            <CameraBar active={activePreset} disabled={Boolean(webglError)} onSelect={look} />
            {onOpenCompare && hasBoth && (
              <button type="button" className="btn btn-sm" onClick={onOpenCompare}>
                Compare models
              </button>
            )}
            <button type="button" className="btn btn-sm" onClick={onToggleExpand}>
              {expanded ? "Compact" : "Expand"}
            </button>
            {!webglError && <MenuButton label="View menu" build={viewMenu} />}
          </div>
        </div>

        <div className="cad-hud-bottom">
          <div className="cad-status-row">
            <div className="cad-probe-slot">
              {probe ? (
                <div className="cad-probe">
                  {coordinateValues([probe.x, probe.y, probe.z], coordinates).map((value, axis) => `${"XYZ"[axis]} ${value}`).join(" · ")}{" "}
                  {coordinates.unit}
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

            {hasSurfaceField && activeFieldMeta && <FieldLegend field={activeFieldMeta} palette={fieldPalette} />}
            {(mode === "heatmap_overlay" || mode === "heatmap") && meshDiff && <DeviationLegend diff={meshDiff} />}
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
                title="Wireframe (Z)"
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
