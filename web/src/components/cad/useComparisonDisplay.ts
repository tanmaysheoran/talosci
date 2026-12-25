import React, { useEffect } from "react";
import * as THREE from "three";
import type { ThemeSpec } from "../../themes";
import type { MeshGeomDiff, PreviewMeshData } from "../../types";
import type { ModelCompareMode } from "./ModelCompareViewport";
import type { CompareSceneCtx, ProbeInfo } from "./three/comparison";
import { deviationColors, vertexDeviations } from "./three/deviation";
import { applySurfaceColor } from "./three/meshGeometry";
import { createStudioGrid, updateStudioLights } from "./three/studio";
import { BASE_AMBER } from "./useCadGeometry";

interface Options {
  ctxRef: React.RefObject<CompareSceneCtx | null>;
  baseMesh: PreviewMeshData | null;
  headMesh: PreviewMeshData | null;
  meshDiff: MeshGeomDiff | null;
  theme: ThemeSpec;
  mode: ModelCompareMode;
  hasBoth: boolean;
  onion: number;
  showWire: boolean;
  showGrid: boolean;
  showSourceColors: boolean;
  setProbe: React.Dispatch<React.SetStateAction<ProbeInfo | null>>;
}

function setOpacity(mesh: THREE.Mesh, opacity: number, transparent: boolean) {
  const material = mesh.material as THREE.MeshStandardMaterial;
  material.transparent = transparent;
  material.opacity = opacity;
  material.depthWrite = true;
}

export function useComparisonDisplay({
  ctxRef, baseMesh, headMesh, meshDiff, theme, mode, hasBoth, onion, showWire, showGrid, showSourceColors, setProbe,
}: Options) {
  useEffect(() => {
    const ctx = ctxRef.current;
    if (!ctx) return;
    ctx.headVertexDevs = null;
    ctx.headHeatColors = null;
  }, [ctxRef, meshDiff, theme]);

  useEffect(() => {
    const ctx = ctxRef.current;
    if (!ctx) return;

    ctx.renderer.setClearColor(theme.three.clearHex, 1);
    updateStudioLights(ctx.baseLights, theme);
    updateStudioLights(ctx.headLights, theme);
    (ctx.probeMarker.material as THREE.MeshBasicMaterial).color.setHex(theme.three.probeColor);

    const showDiff = mode === "diff" && hasBoth;
    const blend = mode === "onion" && hasBoth;
    const source = showSourceColors && !showDiff && !blend;
    const t = onion / 100;

    if (ctx.baseSolid) {
      setOpacity(ctx.baseSolid, blend ? Math.max(0, 1 - t) : 1, blend);
      applySurfaceColor(ctx.baseSolid, source ? ctx.baseSourceColors : null, blend ? BASE_AMBER : theme.three.headNeutral);
    }

    if (ctx.headSolid) {
      if (showDiff && headMesh && meshDiff && !ctx.headHeatColors) {
        ctx.headVertexDevs = vertexDeviations(headMesh, baseMesh, meshDiff);
        ctx.headHeatColors = deviationColors(ctx.headVertexDevs, meshDiff.max_dev_mm, theme.three.unchangedRgb);
      }
      setOpacity(ctx.headSolid, blend ? Math.max(0, t) : 1, blend);
      const colors = showDiff ? ctx.headHeatColors : source ? ctx.headSourceColors : null;
      applySurfaceColor(ctx.headSolid, colors, theme.three.headNeutral);
    }

    for (const wire of [ctx.baseWire, ctx.headWire]) {
      if (!wire) continue;
      wire.visible = showWire;
      (wire.material as THREE.MeshBasicMaterial).color.setHex(theme.three.headWire);
    }
    if (ctx.baseGhostWire) {
      ctx.baseGhostWire.visible = showDiff;
      const material = ctx.baseGhostWire.material as THREE.MeshBasicMaterial;
      material.color.setHex(theme.three.baseWire);
      material.opacity = theme.three.baseWireOpacity;
    }

    if (ctx.baseGrid) {
      ctx.baseGroup.remove(ctx.baseGrid);
      ctx.baseGrid.geometry.dispose();
      ctx.baseGrid = createStudioGrid(ctx.center, ctx.radius, ctx.minZ, theme);
      ctx.baseGrid.visible = showGrid;
      ctx.baseGroup.add(ctx.baseGrid);
    }
    if (ctx.headGrid) {
      ctx.headGroup.remove(ctx.headGrid);
      ctx.headGrid.geometry.dispose();
      ctx.headGrid = createStudioGrid(ctx.center, ctx.radius, ctx.minZ, theme);
      ctx.headGrid.visible = showGrid;
      ctx.headGroup.add(ctx.headGrid);
    }

    if (mode !== "diff") {
      ctx.probeMarker.visible = false;
      setProbe(null);
    }
  }, [ctxRef, mode, hasBoth, onion, showWire, showGrid, showSourceColors, theme, baseMesh, headMesh, meshDiff, setProbe]);
}
