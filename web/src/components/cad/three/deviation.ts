import * as THREE from "three";
import type { MeshGeomDiff, PreviewMeshData } from "../../../types";

type Rgb = [number, number, number];

const DEVIATION_STOPS: Array<[number, Rgb]> = [
  [0.0, [0.15, 0.39, 0.92]],
  [0.32, [0.06, 0.72, 0.51]],
  [0.65, [0.96, 0.62, 0.04]],
  [1.0, [0.94, 0.27, 0.27]],
];

export function deviationToRgb(tRaw: number, unchangedRgb: Rgb): Rgb {
  if (!Number.isFinite(tRaw)) return unchangedRgb;
  const t = Math.max(0, Math.min(1, tRaw));
  if (t <= 0.002) return unchangedRgb;
  for (let i = 0; i < DEVIATION_STOPS.length - 1; i++) {
    const [t0, c0] = DEVIATION_STOPS[i];
    const [t1, c1] = DEVIATION_STOPS[i + 1];
    if (t <= t1) {
      const u = (t - t0) / (t1 - t0);
      return [c0[0] + (c1[0] - c0[0]) * u, c0[1] + (c1[1] - c0[1]) * u, c0[2] + (c1[2] - c0[2]) * u];
    }
  }
  return DEVIATION_STOPS[DEVIATION_STOPS.length - 1][1];
}

const quantize = (value: number) => Math.round(value * 20);

class VertexLookup {
  private readonly slots: Int32Array;

  constructor(private readonly positions: ArrayLike<number>) {
    const count = Math.floor(positions.length / 3);
    let size = 16;
    while (size < count * 2) size *= 2;
    this.slots = new Int32Array(size).fill(-1);
    for (let v = 0; v < count; v++) {
      const slot = this.find(quantize(positions[v * 3]), quantize(positions[v * 3 + 1]), quantize(positions[v * 3 + 2]));
      if (this.slots[slot] < 0) this.slots[slot] = v;
    }
  }

  private find(x: number, y: number, z: number): number {
    const { slots, positions } = this;
    let hash = Math.imul(x, 73856093) ^ Math.imul(y, 19349663) ^ Math.imul(z, 83492791);
    hash = Math.imul(hash ^ (hash >>> 15), 0x2c1b3c6d);
    let slot = (hash ^ (hash >>> 12)) & (slots.length - 1);
    for (let v = slots[slot]; v >= 0; v = slots[slot]) {
      if (quantize(positions[v * 3]) === x && quantize(positions[v * 3 + 1]) === y && quantize(positions[v * 3 + 2]) === z) break;
      slot = (slot + 1) & (slots.length - 1);
    }
    return slot;
  }

  has(x: number, y: number, z: number): boolean {
    return this.slots[this.find(quantize(x), quantize(y), quantize(z))] >= 0;
  }
}

type Samples = NonNullable<MeshGeomDiff["heatmap_samples"]>;

class NearestSample {
  private readonly buckets = new Map<string, number[]>();
  private readonly candidates = new Map<string, number[]>();
  private readonly cell: [number, number, number] = [NaN, NaN, NaN];
  private current: number[] = [];

  constructor(private readonly samples: Samples, private readonly inverseCell: number) {
    samples.forEach(([point], index) => {
      const key = point.map((value) => Math.floor(value * inverseCell)).join();
      const bucket = this.buckets.get(key);
      if (bucket) bucket.push(index);
      else this.buckets.set(key, [index]);
    });
  }

  private near(x: number, y: number, z: number): number[] {
    const key = `${x},${y},${z}`;
    let found = this.candidates.get(key);
    if (!found) {
      found = [];
      for (let dx = -1; dx <= 1; dx++) {
        for (let dy = -1; dy <= 1; dy++) {
          for (let dz = -1; dz <= 1; dz++) {
            for (const index of this.buckets.get(`${x + dx},${y + dy},${z + dz}`) ?? []) found.push(index);
          }
        }
      }
      if (!found.length) {
        const step = Math.max(1, Math.floor(this.samples.length / 256));
        for (let index = 0; index < this.samples.length; index += step) found.push(index);
      }
      this.candidates.set(key, found);
    }
    return found;
  }

  deviation(x: number, y: number, z: number): number {
    const gx = Math.floor(x * this.inverseCell);
    const gy = Math.floor(y * this.inverseCell);
    const gz = Math.floor(z * this.inverseCell);
    const { cell } = this;
    if (gx !== cell[0] || gy !== cell[1] || gz !== cell[2]) {
      this.current = this.near(gx, gy, gz);
      cell[0] = gx;
      cell[1] = gy;
      cell[2] = gz;
    }
    let best = Infinity;
    let deviation = 0;
    for (const index of this.current) {
      const [point, value] = this.samples[index];
      const distance = (x - point[0]) ** 2 + (y - point[1]) ** 2 + (z - point[2]) ** 2;
      if (distance < best) {
        best = distance;
        deviation = value;
      }
    }
    return deviation;
  }
}

/** Estimate deviation at each head vertex. Values are NaN when the comparison has no samples to estimate from. */
export function vertexDeviations(mesh: PreviewMeshData, base: PreviewMeshData | null, diff: MeshGeomDiff): Float32Array {
  const { positions } = mesh;
  const values = new Float32Array(Math.floor(positions.length / 3));
  if (diff.geometry_identical) return values;
  const samples = diff.heatmap_samples ?? [];
  if (!samples.length) return values.fill(NaN);

  const extent = Math.max(...mesh.bbox_max.map((value, axis) => value - mesh.bbox_min[axis]));
  const nearest = new NearestSample(samples, 1 / Math.max(12, extent / 28));
  const unchanged = new VertexLookup(base?.positions ?? []);
  const min = diff.change_bbox_min;
  const max = diff.change_bbox_max;
  const pad = 2;
  for (let v = 0; v < values.length; v++) {
    const x = positions[v * 3];
    const y = positions[v * 3 + 1];
    const z = positions[v * 3 + 2];
    if (min && max && (x < min[0] - pad || x > max[0] + pad || y < min[1] - pad || y > max[1] + pad
      || z < min[2] - pad || z > max[2] + pad)) continue;
    if (!unchanged.has(x, y, z)) values[v] = nearest.deviation(x, y, z);
  }
  return values;
}

export function paintDeviations(colors: THREE.BufferAttribute, values: Float32Array, maxDeviation: number, unchangedRgb: Rgb) {
  const scale = 1 / Math.max(maxDeviation, 1e-4);
  for (let v = 0; v < values.length; v++) {
    const [r, g, b] = deviationToRgb(values[v] * scale, unchangedRgb);
    colors.setXYZ(v, r, g, b);
  }
  colors.needsUpdate = true;
}

export function deviationColors(values: Float32Array, maxDeviation: number, unchangedRgb: Rgb): THREE.BufferAttribute {
  const colors = new THREE.BufferAttribute(new Float32Array(values.length * 3), 3);
  paintDeviations(colors, values, maxDeviation, unchangedRgb);
  return colors;
}
