import * as THREE from "three";
import type { FormatScene, SceneField, SceneGeometry } from "../../core/formatPreview";

export const MISSING_COLOR = "#828992";
export const FIELD_LOW = "#2764be";
export const FIELD_HIGH = "#ec762a";

export interface SceneMetrics {
  vertices: number;
  triangles: number;
  parts: number;
  size: [number, number, number] | null;
}

export function sceneMetrics(scene: FormatScene): SceneMetrics {
  const source = scene.geometry;
  if (!source) return { vertices: 0, triangles: 0, parts: scene.objects.length, size: null };
  let [minX, minY, minZ] = [Infinity, Infinity, Infinity];
  let [maxX, maxY, maxZ] = [-Infinity, -Infinity, -Infinity];
  for (let at = 0; at < source.positions.length; at += 3) {
    const x = source.positions[at];
    const y = source.positions[at + 1];
    const z = source.positions[at + 2];
    minX = Math.min(minX, x);
    minY = Math.min(minY, y);
    minZ = Math.min(minZ, z);
    maxX = Math.max(maxX, x);
    maxY = Math.max(maxY, y);
    maxZ = Math.max(maxZ, z);
  }
  const size: [number, number, number] | null = minX === Infinity
    ? null
    : [maxX - minX, maxY - minY, maxZ - minZ];
  return {
    vertices: source.positions.length / 3,
    triangles: source.indices.length / 3,
    parts: scene.objects.length,
    size,
  };
}

export function fieldRange(field: SceneField): [number, number] | null {
  let low = Infinity;
  let high = -Infinity;
  for (const sample of field.values) {
    if (sample === null) continue;
    low = Math.min(low, sample);
    high = Math.max(high, sample);
  }
  return low === Infinity ? null : [low, high];
}

export function faceSamples(source: SceneGeometry, field: SceneField, face: number): (number | null)[] {
  if (field.association === "face") return [field.values[face]];
  const at = face * 3;
  return [field.values[source.indices[at]], field.values[source.indices[at + 1]], field.values[source.indices[at + 2]]];
}

export function sourceGeometry(source: SceneGeometry): THREE.BufferGeometry {
  const geometry = new THREE.BufferGeometry();
  geometry.setAttribute("position", new THREE.Float32BufferAttribute(source.positions, 3));
  geometry.setIndex(source.indices);
  geometry.computeVertexNormals();
  if (source.vertex_colors) {
    const colors = new Float32Array(source.vertex_colors.length);
    const color = new THREE.Color();
    for (let at = 0; at < colors.length; at += 3) {
      color.setRGB(source.vertex_colors[at], source.vertex_colors[at + 1], source.vertex_colors[at + 2], THREE.SRGBColorSpace);
      color.toArray(colors, at);
    }
    geometry.setAttribute("color", new THREE.BufferAttribute(colors, 3));
  }
  return geometry;
}

export function fieldColors(
  source: SceneGeometry, field: SceneField, range: [number, number] | null,
): THREE.BufferAttribute {
  const colors = new Float32Array(source.indices.length * 3);
  const missing = new THREE.Color(MISSING_COLOR);
  const low = new THREE.Color(FIELD_LOW);
  const high = new THREE.Color(FIELD_HIGH);
  const color = new THREE.Color();
  const [min, max] = range ?? [0, 0];
  const scale = Math.max(Math.abs(min), Math.abs(max)) || 1;
  const span = max / scale - min / scale;
  for (let face = 0; face < source.indices.length / 3; face++) {
    const samples = faceSamples(source, field, face);
    const complete = samples.every((sample) => sample !== null);
    for (let corner = 0; corner < 3; corner++) {
      const sample = complete ? samples[field.association === "face" ? 0 : corner] : null;
      const paint = sample === null ? missing : color.copy(low).lerp(high, span ? (sample / scale - min / scale) / span : 0.5);
      paint.toArray(colors, (face * 3 + corner) * 3);
    }
  }
  return new THREE.BufferAttribute(colors, 3);
}

export function partBox(scene: FormatScene, partIndex: number): THREE.Box3 {
  const box = new THREE.Box3();
  const source = scene.geometry;
  const part = scene.objects[partIndex];
  if (!source || !part) return box;
  const point = new THREE.Vector3();
  const end = (part.first_triangle + part.triangle_count) * 3;
  for (let at = part.first_triangle * 3; at < end; at++) {
    const index = source.indices[at] * 3;
    box.expandByPoint(point.fromArray(source.positions, index));
  }
  return box;
}
