import React,{ useEffect } from "react";
import * as THREE from "three";
import type { ThemeSpec } from "../../themes";
import type {
GeometryCheckReport,
MeshGeomDiff,
PreviewMeshData,
SurfaceFieldBundle,
} from "../../types";
import { deviationColors, vertexDeviations } from "./three/deviation";
import {
buildBufferGeometry,
buildScalarFieldGeometry,sourceColorAttribute,type FieldPalette
} from "./three/meshGeometry";
import type { CadScene } from "./three/cadScene";
import {
  createBoxWireframe,
  createStudioGrid,
  disposeGroup,
  frameModel,
} from "./three/studio";
import type { CameraPreset } from "./three/views";

export const BASE_AMBER = 0xd97706;

interface Options {
  sceneCtxRef: React.RefObject<CadScene | null>;
  surfaceField: SurfaceFieldBundle | null;
  activeFieldKey: string;
  fieldPalette: FieldPalette;
  showSlices: boolean;
  headMesh: PreviewMeshData | null;
  baseMesh: PreviewMeshData | null;
  meshDiff: MeshGeomDiff | null;
  theme: ThemeSpec;
  baseOpacity: number;
  geometryCheck: GeometryCheckReport | null;
  hasViolations: boolean;
  pins: { id: string | number; label: string; point_mm: [number, number, number]; }[] | undefined;
  viewKey: string | undefined;
  setActivePreset: React.Dispatch<React.SetStateAction<CameraPreset>>;
}

export function useCadGeometry({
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
}: Options) {
  useEffect(() => {
    const ctx = sceneCtxRef.current;
    if (!ctx) return;

    disposeGroup(ctx.rootGroup);
    ctx.headSolid = null;
    ctx.headWire = null;
    ctx.baseSolid = null;
    ctx.baseWire = null;
    ctx.fieldSurfaceMesh = null;
    ctx.fieldSurfaceValues = null;
    ctx.fieldSliceMeshes = [];
    ctx.legalityLines = [];
    ctx.gridHelper = null;
    ctx.headVertexDevs = null;
    ctx.headHeatColors = null;
    ctx.headSourceColors = null;
    ctx.baseSourceColors = null;

    const unionBox = new THREE.Box3();

    if (surfaceField && activeFieldKey) {
      if (surfaceField.surface && surfaceField.surface.positions.length > 0) {
        const { geometry, vertexValues } = buildScalarFieldGeometry(
          surfaceField.surface,
          activeFieldKey,
          fieldPalette,
        );
        if (geometry.boundingBox) unionBox.union(geometry.boundingBox);
        const sfMat = new THREE.MeshPhysicalMaterial({
          vertexColors: true,
          roughness: 0.36,
          metalness: 0.08,
          side: THREE.DoubleSide,
        });
        const sfMesh = new THREE.Mesh(geometry, sfMat);
        ctx.rootGroup.add(sfMesh);
        ctx.fieldSurfaceMesh = sfMesh;
        ctx.fieldSurfaceValues = vertexValues;
      }
      for (const slice of surfaceField.slices ?? []) {
        if (!slice.positions.length || !slice.fields[activeFieldKey]) continue;
        const { geometry } = buildScalarFieldGeometry(slice, activeFieldKey, fieldPalette);
        if (geometry.boundingBox) unionBox.union(geometry.boundingBox);
        const sliceMat = new THREE.MeshBasicMaterial({
          vertexColors: true,
          transparent: true,
          opacity: 0.72,
          side: THREE.DoubleSide,
          depthWrite: false,
        });
        const sliceMesh = new THREE.Mesh(geometry, sliceMat);
        sliceMesh.visible = showSlices;
        ctx.rootGroup.add(sliceMesh);
        ctx.fieldSliceMeshes.push(sliceMesh);
      }
    }

    if (headMesh && headMesh.positions.length > 0) {
      const geometry = buildBufferGeometry(headMesh);
      if (baseMesh && meshDiff) {
        ctx.headVertexDevs = vertexDeviations(headMesh, baseMesh, meshDiff);
        ctx.headHeatColors = deviationColors(ctx.headVertexDevs, meshDiff.max_dev_mm, theme.three.unchangedRgb);
      }
      ctx.headSourceColors = sourceColorAttribute(headMesh);
      if (geometry.boundingBox) unionBox.union(geometry.boundingBox);

      const solidMat = new THREE.MeshPhysicalMaterial({
        color: theme.three.headNeutral,
        roughness: 0.34,
        metalness: 0.14,
        clearcoat: 0.3,
        clearcoatRoughness: 0.25,
        polygonOffset: true,
        polygonOffsetFactor: 1,
        polygonOffsetUnits: 1,
        side: THREE.DoubleSide,
      });
      const headSolid = new THREE.Mesh(geometry, solidMat);
      ctx.rootGroup.add(headSolid);
      ctx.headSolid = headSolid;

      const wireMat = new THREE.MeshBasicMaterial({
        color: theme.three.headWire,
        wireframe: true,
        transparent: true,
        opacity: 0.16,
      });
      const headWire = new THREE.Mesh(geometry, wireMat);
      ctx.rootGroup.add(headWire);
      ctx.headWire = headWire;
    }

    if (baseMesh && baseMesh.positions.length > 0) {
      const geometry = buildBufferGeometry(baseMesh);
      ctx.baseSourceColors = sourceColorAttribute(baseMesh);
      if (geometry.boundingBox) unionBox.union(geometry.boundingBox);

      const baseSolidMat = new THREE.MeshPhysicalMaterial({
        color: BASE_AMBER,
        roughness: 0.42,
        metalness: 0.12,
        transparent: true,
        opacity: baseOpacity,
        depthWrite: false,
        side: THREE.DoubleSide,
      });
      const baseSolid = new THREE.Mesh(geometry, baseSolidMat);
      ctx.rootGroup.add(baseSolid);
      ctx.baseSolid = baseSolid;

      const baseWireMat = new THREE.MeshBasicMaterial({
        color: theme.three.baseWire,
        wireframe: true,
        transparent: true,
        opacity: theme.three.baseWireOpacity,
      });
      const baseWire = new THREE.Mesh(geometry, baseWireMat);
      ctx.rootGroup.add(baseWire);
      ctx.baseWire = baseWire;
    }

    if (geometryCheck?.legality_box_mm) {
      const lines = createBoxWireframe(
        geometryCheck.legality_box_mm,
        hasViolations ? 0xef4444 : theme.three.legalityOk,
        hasViolations ? 0.78 : 0.48,
      );
      ctx.rootGroup.add(lines);
      ctx.legalityLines.push(lines);
    }

    for (const ko of geometryCheck?.keepout_boxes_mm ?? []) {
      const koLines = createBoxWireframe(ko, 0xf59e0b, 0.72, 1);
      ctx.rootGroup.add(koLines);
      ctx.legalityLines.push(koLines);
    }

    for (const pin of pins ?? []) {
      const pGeo = new THREE.SphereGeometry(6, 14, 14);
      const pMat = new THREE.MeshBasicMaterial({ color: 0xf97316 });
      const pMesh = new THREE.Mesh(pGeo, pMat);
      pMesh.position.set(pin.point_mm[0], pin.point_mm[1], pin.point_mm[2]);
      ctx.rootGroup.add(pMesh);
    }

    if (!unionBox.isEmpty()) {
      if (frameModel(ctx, unionBox, viewKey)) setActivePreset("iso");
      const { center, radius } = ctx;

      const grid = createStudioGrid(center, radius, unionBox.min.z, theme);
      ctx.rootGroup.add(grid);
      ctx.gridHelper = grid;

      const axes = new THREE.AxesHelper(radius * 0.28);
      axes.position.set(unionBox.min.x - 42, unionBox.min.y - 42, unionBox.min.z - 26);
      ctx.rootGroup.add(axes);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [baseMesh, headMesh, meshDiff, geometryCheck, hasViolations, surfaceField, activeFieldKey, fieldPalette, pins]);

}
