import React,{ useEffect } from "react";
import * as THREE from "three";
import type { ThemeSpec } from "../../themes";
import type { MeshGeomDiff,PreviewMeshData } from "../../types";
import { buildBufferGeometry } from "./three/meshGeometry";
import {
createStudioGrid,
disposeGroup,
presetPosition,type CameraPreset
} from "./three/studio";
import type { CompareSceneCtx } from "./three/comparison";

interface Options {
  ctxRef: React.RefObject<CompareSceneCtx | null>;
  baseMesh: PreviewMeshData | null;
  theme: ThemeSpec;
  headMesh: PreviewMeshData | null;
  meshDiff: MeshGeomDiff | null;
  setActivePreset: React.Dispatch<React.SetStateAction<CameraPreset>>;
}

export function useComparisonGeometry({
  ctxRef,
  baseMesh,
  theme,
  headMesh,
  meshDiff,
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

    const unionBox = new THREE.Box3();

    if (baseMesh && baseMesh.positions.length > 0) {
      const { geometry } = buildBufferGeometry(
        baseMesh,
        null,
        null,
        false,
        theme.three.unchangedRgb,
      );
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
      const baseWire = new THREE.Mesh(geometry.clone(), baseWireMat);
      ctx.baseGroup.add(baseWire);
      ctx.baseWire = baseWire;

      const ghostMat = new THREE.MeshBasicMaterial({
        color: theme.three.baseWire,
        wireframe: true,
        transparent: true,
        opacity: theme.three.baseWireOpacity,
      });
      const baseGhostWire = new THREE.Mesh(geometry.clone(), ghostMat);
      ctx.headGroup.add(baseGhostWire);
      ctx.baseGhostWire = baseGhostWire;
    }

    if (headMesh && headMesh.positions.length > 0) {
      const { geometry, vertexDevs } = buildBufferGeometry(
        headMesh,
        baseMesh,
        meshDiff,
        true,
        theme.three.unchangedRgb,
      );
      ctx.headVertexDevs = vertexDevs;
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
      const headWire = new THREE.Mesh(geometry.clone(), headWireMat);
      ctx.headGroup.add(headWire);
      ctx.headWire = headWire;
    }

    if (!unionBox.isEmpty()) {
      const center = new THREE.Vector3();
      const size = new THREE.Vector3();
      unionBox.getCenter(center);
      unionBox.getSize(size);
      const radius = Math.max(size.length() * 0.5, 100);
      ctx.center = center;
      ctx.radius = radius;
      ctx.minZ = unionBox.min.z;

      const bGrid = createStudioGrid(center, radius, unionBox.min.z, theme);
      const hGrid = createStudioGrid(center, radius, unionBox.min.z, theme);
      ctx.baseGroup.add(bGrid);
      ctx.headGroup.add(hGrid);
      ctx.baseGrid = bGrid;
      ctx.headGrid = hGrid;

      const isoPos = presetPosition("iso", center, radius);
      ctx.camera.position.copy(isoPos);
      ctx.controls.target.copy(center);
      ctx.controls.update();
      setActivePreset("iso");
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [baseMesh, headMesh, meshDiff]);
}
