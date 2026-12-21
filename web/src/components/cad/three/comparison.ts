import type * as THREE from "three";
import type { OrbitControls } from "three/examples/jsm/controls/OrbitControls.js";
import type { StudioLights } from "./studio";

export interface ProbeInfo {
  x: number;
  y: number;
  z: number;
  devMm: number | null;
}

interface AnimTarget {
  startPos: THREE.Vector3;
  endPos: THREE.Vector3;
  startTarget: THREE.Vector3;
  endTarget: THREE.Vector3;
  startTime: number;
  duration: number;
}

export interface CompareSceneCtx {
  renderer: THREE.WebGLRenderer;
  camera: THREE.PerspectiveCamera;
  controls: OrbitControls;
  baseScene: THREE.Scene;
  headScene: THREE.Scene;
  baseLights: StudioLights;
  headLights: StudioLights;
  baseGroup: THREE.Group;
  headGroup: THREE.Group;
  baseSolid: THREE.Mesh | null;
  baseWire: THREE.Mesh | null;
  baseGrid: THREE.GridHelper | null;
  headSolid: THREE.Mesh | null;
  headWire: THREE.Mesh | null;
  baseGhostWire: THREE.Mesh | null;
  headGrid: THREE.GridHelper | null;
  probeMarker: THREE.Mesh;
  headVertexDevs: Float32Array | null;
  center: THREE.Vector3;
  radius: number;
  minZ: number;
  animTarget: AnimTarget | null;
}

