import * as THREE from "three";
import type { ThemeSpec } from "../../../themes";

export type CameraPreset = "iso" | "front" | "side" | "top" | "rear";

export interface StudioLights {
  hemi: THREE.HemisphereLight;
  keyLight: THREE.DirectionalLight;
  fillLight: THREE.DirectionalLight;
  underBounce: THREE.DirectionalLight;
}

export function addStudioLights(scene: THREE.Scene, theme: ThemeSpec): StudioLights {
  const hemi = new THREE.HemisphereLight(
    theme.three.hemiSky,
    theme.three.hemiGround,
    theme.three.hemiIntensity,
  );
  hemi.position.set(0, 0, 2200);
  scene.add(hemi);

  const keyLight = new THREE.DirectionalLight(0xffffff, theme.three.keyIntensity);
  keyLight.position.set(1000, -1200, 1600);
  scene.add(keyLight);

  const fillLight = new THREE.DirectionalLight(0xe4e4e7, theme.three.fillIntensity);
  fillLight.position.set(-1100, 900, 800);
  scene.add(fillLight);

  const underBounce = new THREE.DirectionalLight(0xa1a1aa, 0.42);
  underBounce.position.set(200, 200, -1000);
  scene.add(underBounce);

  return { hemi, keyLight, fillLight, underBounce };
}

export function updateStudioLights(lights: StudioLights, theme: ThemeSpec): void {
  lights.hemi.color.setHex(theme.three.hemiSky);
  lights.hemi.groundColor.setHex(theme.three.hemiGround);
  lights.hemi.intensity = theme.three.hemiIntensity;
  lights.keyLight.intensity = theme.three.keyIntensity;
  lights.fillLight.intensity = theme.three.fillIntensity;
}

export function presetPosition(
  preset: CameraPreset,
  center: THREE.Vector3,
  radius: number,
): THREE.Vector3 {
  const dist = Math.max(radius * 2.25, 180);
  const endPos = center.clone();
  switch (preset) {
    case "iso":
      endPos.add(new THREE.Vector3(dist * 0.7, -dist * 0.84, dist * 0.4));
      break;
    case "front":
      endPos.add(new THREE.Vector3(-dist * 1.15, 0, dist * 0.06));
      break;
    case "rear":
      endPos.add(new THREE.Vector3(dist * 1.15, 0, dist * 0.06));
      break;
    case "side":
      endPos.add(new THREE.Vector3(0, -dist * 1.18, dist * 0.04));
      break;
    case "top":
      endPos.add(new THREE.Vector3(0.01, -0.01, dist * 1.24));
      break;
  }
  return endPos;
}

export function createStudioGrid(
  center: THREE.Vector3,
  radius: number,
  minZ: number,
  theme: ThemeSpec,
): THREE.GridHelper {
  const gridSize = Math.ceil((radius * 3.6) / 100) * 100;
  const grid = new THREE.GridHelper(
    gridSize,
    28,
    theme.three.gridCenter,
    theme.three.gridLines,
  );
  grid.rotation.x = Math.PI / 2;
  grid.position.set(center.x, center.y, minZ - 28);
  return grid;
}

export function disposeGroup(group: THREE.Group): void {
  while (group.children.length > 0) {
    const child = group.children[0];
    group.remove(child);
    child.traverse((obj) => {
      if ("geometry" in obj && obj.geometry instanceof THREE.BufferGeometry) {
        obj.geometry.dispose();
      }
      if ("material" in obj && obj.material) {
        const mats = Array.isArray(obj.material) ? obj.material : [obj.material];
        for (const m of mats) {
          if (m instanceof THREE.Material) m.dispose();
        }
      }
    });
  }
}
