import type * as THREE from "three";
import type { FramedContext } from "./studio";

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

export interface CadScene extends FramedContext {
  renderer: THREE.WebGLRenderer;
  scene: THREE.Scene;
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
}

export function probedSurface({ fieldSurfaceMesh, headSolid, baseSolid }: CadScene): THREE.Mesh | null {
  return [fieldSurfaceMesh, headSolid, baseSolid].find((mesh) => mesh?.visible) ?? null;
}
