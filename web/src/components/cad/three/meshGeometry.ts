import * as THREE from "three";
import type { PreviewMeshData, SurfaceFieldMesh } from "../../../types";

export type FieldPalette = "diverging" | "viridis";

/** Drawn where a field has no value, so gaps are not mistaken for a point on the color scale. */
export const MISSING_VALUE_RGB: [number, number, number] = [0.34, 0.35, 0.38];

export function scalarFieldToRgb(
  tRaw: number,
  palette: FieldPalette = "diverging",
): [number, number, number] {
  if (!Number.isFinite(tRaw)) return MISSING_VALUE_RGB;
  const t = Math.max(0, Math.min(1, tRaw));
  const stops: Array<[number, [number, number, number]]> =
    palette === "diverging"
      ? [
          [0.0, [0.11, 0.25, 0.78]],
          [0.25, [0.22, 0.62, 0.92]],
          [0.5, [0.94, 0.95, 0.96]],
          [0.75, [0.96, 0.55, 0.24]],
          [1.0, [0.78, 0.14, 0.18]],
        ]
      : [
          [0.0, [0.16, 0.05, 0.34]],
          [0.33, [0.13, 0.42, 0.56]],
          [0.66, [0.28, 0.76, 0.44]],
          [1.0, [0.98, 0.9, 0.15]],
        ];
  for (let i = 0; i < stops.length - 1; i++) {
    const [t0, c0] = stops[i];
    const [t1, c1] = stops[i + 1];
    if (t >= t0 && t <= t1) {
      const u = (t - t0) / Math.max(t1 - t0, 1e-6);
      return [
        c0[0] + (c1[0] - c0[0]) * u,
        c0[1] + (c1[1] - c0[1]) * u,
        c0[2] + (c1[2] - c0[2]) * u,
      ];
    }
  }
  return stops[stops.length - 1][1];
}

/** Combine field limits, ignoring limits that were not reported. */
export function mergeLimits(
  a: { min: number | null; max: number | null },
  b: { min: number | null; max: number | null },
): { min: number | null; max: number | null } {
  const pick = (choose: (...values: number[]) => number, values: (number | null)[]) => {
    const known = values.filter((value): value is number => typeof value === "number" && Number.isFinite(value));
    return known.length ? choose(...known) : null;
  };
  return { min: pick(Math.min, [a.min, b.min]), max: pick(Math.max, [a.max, b.max]) };
}

/** Color a field surface. Vertices without a value are NaN in `vertexValues`. */
export function buildScalarFieldGeometry(
  mesh: SurfaceFieldMesh,
  fieldKey: string,
  palette: FieldPalette,
): { geometry: THREE.BufferGeometry; vertexValues: Float32Array } {
  const geometry = new THREE.BufferGeometry();
  const positions = new Float32Array(mesh.positions);
  geometry.setAttribute("position", new THREE.BufferAttribute(positions, 3));
  geometry.setIndex(new THREE.BufferAttribute(new Uint32Array(mesh.indices), 1));
  geometry.computeVertexNormals();

  const vertices = Math.floor(positions.length / 3);
  const scalar = mesh.fields[fieldKey];
  const min = scalar?.min ?? NaN;
  const span = Math.max((scalar?.max ?? NaN) - min, 1e-6);
  const vertexValues = new Float32Array(vertices);
  const colors = new Float32Array(vertices * 3);
  for (let v = 0; v < vertices; v++) {
    const value = scalar?.values[v] ?? NaN;
    vertexValues[v] = value;
    colors.set(scalarFieldToRgb((value - min) / span, palette), v * 3);
  }

  geometry.setAttribute("color", new THREE.BufferAttribute(colors, 3));
  geometry.computeBoundingBox();
  geometry.computeBoundingSphere();
  return { geometry, vertexValues };
}

/** Upload a preview without copying arrays that are already typed. */
export function buildBufferGeometry(mesh: PreviewMeshData): THREE.BufferGeometry {
  const geometry = new THREE.BufferGeometry();
  const floats = (values: number[] | Float32Array) => (values instanceof Float32Array ? values : new Float32Array(values));
  const indices = mesh.indices instanceof Uint32Array ? mesh.indices : new Uint32Array(mesh.indices);
  geometry.setAttribute("position", new THREE.BufferAttribute(floats(mesh.positions), 3));
  geometry.setIndex(new THREE.BufferAttribute(indices, 1));
  if (mesh.normals && mesh.normals.length === mesh.positions.length) {
    geometry.setAttribute("normal", new THREE.BufferAttribute(floats(mesh.normals), 3));
  } else {
    geometry.computeVertexNormals();
  }
  geometry.computeBoundingBox();
  geometry.computeBoundingSphere();
  return geometry;
}

const SRGB_STEPS = 4095;
let linearTable: Float32Array | undefined;

/** Convert sRGB source colors to the linear values Three.js expects for vertex colors. */
export function sourceColorAttribute(mesh: PreviewMeshData): THREE.BufferAttribute | null {
  const source = mesh.vertex_colors;
  if (!source?.length || source.length !== mesh.positions.length) return null;
  linearTable ??= Float32Array.from({ length: SRGB_STEPS + 1 }, (_, step) => {
    const value = step / SRGB_STEPS;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  const colors = new Float32Array(source.length);
  for (let i = 0; i < source.length; i++) {
    colors[i] = linearTable[Math.round(Math.max(0, Math.min(1, source[i])) * SRGB_STEPS)];
  }
  return new THREE.BufferAttribute(colors, 3);
}

/** Color a surface per vertex, or with one color when `colors` is null. */
export function applySurfaceColor(mesh: THREE.Mesh, colors: THREE.BufferAttribute | null, solidHex: number) {
  const material = mesh.material as THREE.MeshStandardMaterial;
  if (colors) mesh.geometry.setAttribute("color", colors);
  material.vertexColors = colors !== null;
  material.color.setHex(colors ? 0xffffff : solidHex);
  material.needsUpdate = true;
}
