import React,{ useEffect } from "react";
import * as THREE from "three";
import type { ThemeSpec } from "../../themes";
import type { PreviewMeshData } from "../../types";
import { buildBufferGeometry,sourceColorAttribute } from "./three/meshGeometry";
import {
createStudioGrid,
disposeGroup
} from "./three/studio";
import type { CameraPreset } from "./three/views";
import { frameComparison,type CompareSceneCtx } from "./three/comparison";

interface Options {
  ctxRef: React.RefObject<CompareSceneCtx | null>;
  baseMesh: PreviewMeshData | null;
  theme: ThemeSpec;
  headMesh: PreviewMeshData | null;
  viewKey: string | undefined;
  setActivePreset: React.Dispatch<React.SetStateAction<CameraPreset>>;
}

export function useComparisonGeometry({
  ctxRef,
  baseMesh,
  theme,
  headMesh,
  viewKey,
  setActivePreset,
}: Options) {
  useEffect(() => {
    const ctx = ctxRef.current;
    if (!ctx) return;

    disposeGroup(ctx.baseGroup);
    disposeGroup(ctx.headGroup);
    ctx.baseSolid = null;
    ctx.baseWire = null;
    ctx.baseGrid = null;
    ctx.headSolid = null;
    ctx.headWire = null;
    ctx.baseGhostWire = null;
    ctx.headGrid = null;
    ctx.headVertexDevs = null;
    ctx.headHeatColors = null;
    ctx.headSourceColors = null;
    ctx.baseSourceColors = null;

    const unionBox = new THREE.Box3();

    if (baseMesh && baseMesh.positions.length > 0) {
      const geometry = buildBufferGeometry(baseMesh);
      ctx.baseSourceColors = sourceColorAttribute(baseMesh);
      if (geometry.boundingBox) unionBox.union(geometry.boundingBox);

      const baseMat = new THREE.MeshStandardMaterial({
        color: theme.three.headNeutral,
        metalness: 0.14,
        roughness: 0.42,
        side: THREE.DoubleSide,
      });
      const baseSolid = new THREE.Mesh(geometry, baseMat);
      ctx.baseGroup.add(baseSolid);
      ctx.baseSolid = baseSolid;

      const baseWireMat = new THREE.MeshBasicMaterial({
        color: theme.three.headWire,
        wireframe: true,
        transparent: true,
        opacity: 0.24,
      });
      const baseWire = new THREE.Mesh(geometry, baseWireMat);
      ctx.baseGroup.add(baseWire);
      ctx.baseWire = baseWire;

      const ghostMat = new THREE.MeshBasicMaterial({
        color: theme.three.baseWire,
        wireframe: true,
        transparent: true,
        opacity: theme.three.baseWireOpacity,
      });
      const baseGhostWire = new THREE.Mesh(geometry, ghostMat);
      ctx.headGroup.add(baseGhostWire);
      ctx.baseGhostWire = baseGhostWire;
    }

    if (headMesh && headMesh.positions.length > 0) {
      const geometry = buildBufferGeometry(headMesh);
      ctx.headSourceColors = sourceColorAttribute(headMesh);
      if (geometry.boundingBox) unionBox.union(geometry.boundingBox);

      const headMat = new THREE.MeshStandardMaterial({
        color: theme.three.headNeutral,
        metalness: 0.14,
        roughness: 0.42,
        side: THREE.DoubleSide,
      });
      const headSolid = new THREE.Mesh(geometry, headMat);
      ctx.headGroup.add(headSolid);
      ctx.headSolid = headSolid;

      const headWireMat = new THREE.MeshBasicMaterial({
        color: theme.three.headWire,
        wireframe: true,
        transparent: true,
        opacity: 0.24,
      });
      const headWire = new THREE.Mesh(geometry, headWireMat);
      ctx.headGroup.add(headWire);
      ctx.headWire = headWire;
    }

    if (!unionBox.isEmpty()) {
      if (frameComparison(ctx, unionBox, ctx.paneAspect(), viewKey)) setActivePreset("iso");
      ctx.baseGrid = createStudioGrid(ctx.center, ctx.radius, ctx.minZ, theme);
      ctx.headGrid = createStudioGrid(ctx.center, ctx.radius, ctx.minZ, theme);
      ctx.baseGroup.add(ctx.baseGrid);
      ctx.headGroup.add(ctx.headGrid);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [baseMesh, headMesh]);
}
