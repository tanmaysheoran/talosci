import React,{ useEffect } from "react";
import * as THREE from "three";
import type { ThemeSpec } from "../../themes";
import type {
MeshGeomDiff,
PreviewMeshData,
SurfaceFieldBundle
} from "../../types";
import {
deviationToRgb
} from "./three/meshGeometry";
import type { CadScene,DisplayMode } from "./Viewport3D";

interface Options {
  sceneCtxRef: React.RefObject<CadScene | null>;
  theme: ThemeSpec;
  hasViolations: boolean;
  meshDiff: MeshGeomDiff | null;
  mode: DisplayMode;
  showWire: boolean;
  baseOpacity: number;
  showLegalityBox: boolean;
  showSlices: boolean;
  showGrid: boolean;
  autoRotate: boolean;
  baseMesh: PreviewMeshData | null;
  headMesh: PreviewMeshData | null;
  surfaceField: SurfaceFieldBundle | null;
  mountRef: React.RefObject<HTMLDivElement | null>;
  expanded: boolean;
}

export function useCadDisplay({
  sceneCtxRef,
  theme,
  hasViolations,
  meshDiff,
  mode,
  showWire,
  baseOpacity,
  showLegalityBox,
  showSlices,
  showGrid,
  autoRotate,
  baseMesh,
  headMesh,
  surfaceField,
  mountRef,
  expanded,
}: Options) {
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
    if (ctx.legalityLines[0] && !hasViolations) {
      (ctx.legalityLines[0].material as THREE.LineBasicMaterial).color.setHex(theme.three.legalityOk);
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
    for (const line of ctx.legalityLines) {
      line.visible = showLegalityBox;
    }
    for (const sl of ctx.fieldSliceMeshes) {
      sl.visible = showSlices;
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
    showSlices,
    showGrid,
    autoRotate,
    baseOpacity,
    baseMesh,
    headMesh,
    surfaceField,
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
}
