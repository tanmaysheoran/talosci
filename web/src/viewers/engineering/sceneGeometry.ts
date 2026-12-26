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

const CREASE_COS = Math.cos(Math.PI / 4);

function creasedNormals(source: SceneGeometry) {
  const vertexCount = source.positions.length / 3;
  const cornerCount = source.indices.length;
  const offsets = new Uint32Array(vertexCount + 1);
  for (const vertex of source.indices) offsets[vertex + 1]++;
  for (let vertex = 0; vertex < vertexCount; vertex++) offsets[vertex + 1] += offsets[vertex];
  const cursor = offsets.slice(0, vertexCount);
  const corners = new Uint32Array(cornerCount);
  for (let corner = 0; corner < cornerCount; corner++) {
    corners[cursor[source.indices[corner]]++] = corner;
  }

  let normalSums = new Float32Array(vertexCount * 3);
  let normalCapacity = vertexCount;
  let outputCount = vertexCount;
  let splitSources: Uint32Array | undefined;
  let splitCount = 0;
  let remapped: Uint32Array | undefined;
  const seedX: number[] = [];
  const seedY: number[] = [];
  const seedZ: number[] = [];
  const validSeed: boolean[] = [];
  const groupIds: number[] = [];

  for (let vertex = 0; vertex < vertexCount; vertex++) {
    let groups = 0;
    for (let slot = offsets[vertex]; slot < offsets[vertex + 1]; slot++) {
      const corner = corners[slot];
      const face = Math.floor(corner / 3) * 3;
      const first = source.indices[face] * 3;
      const second = source.indices[face + 1] * 3;
      const third = source.indices[face + 2] * 3;
      const abX = source.positions[second] - source.positions[first];
      const abY = source.positions[second + 1] - source.positions[first + 1];
      const abZ = source.positions[second + 2] - source.positions[first + 2];
      const acX = source.positions[third] - source.positions[first];
      const acY = source.positions[third + 1] - source.positions[first + 1];
      const acZ = source.positions[third + 2] - source.positions[first + 2];
      const x = abY * acZ - abZ * acY;
      const y = abZ * acX - abX * acZ;
      const z = abX * acY - abY * acX;
      const length = Math.hypot(x, y, z);
      const nx = length ? x / length : 0;
      const ny = length ? y / length : 0;
      const nz = length ? z / length : 0;
      let group = length ? -1 : groups ? 0 : -1;
      for (let candidate = 0; group < 0 && candidate < groups; candidate++) {
        if (!validSeed[candidate] || nx * seedX[candidate] + ny * seedY[candidate] + nz * seedZ[candidate] >= CREASE_COS) {
          group = candidate;
        }
      }
      if (group < 0) {
        group = groups++;
        validSeed[group] = length > 0;
        seedX[group] = nx;
        seedY[group] = ny;
        seedZ[group] = nz;
        if (group === 0) groupIds[group] = vertex;
        else {
          remapped ??= new Uint32Array(source.indices);
          if (!splitSources) splitSources = new Uint32Array(Math.min(16, cornerCount));
          if (splitCount === splitSources.length) {
            const grown = new Uint32Array(Math.min(cornerCount, Math.max(16, splitSources.length * 2)));
            grown.set(splitSources);
            splitSources = grown;
          }
          if (outputCount === normalCapacity) {
            normalCapacity = Math.max(outputCount + 1, normalCapacity * 2);
            const grown = new Float32Array(normalCapacity * 3);
            grown.set(normalSums);
            normalSums = grown;
          }
          groupIds[group] = outputCount++;
          splitSources[splitCount++] = vertex;
        }
      } else if (length && !validSeed[group]) {
        validSeed[group] = true;
        seedX[group] = nx;
        seedY[group] = ny;
        seedZ[group] = nz;
      }
      const output = groupIds[group] * 3;
      normalSums[output] += x;
      normalSums[output + 1] += y;
      normalSums[output + 2] += z;
      if (remapped) remapped[corner] = groupIds[group];
    }
  }

  for (let at = 0; at < outputCount * 3; at += 3) {
    const length = Math.hypot(normalSums[at], normalSums[at + 1], normalSums[at + 2]);
    if (length) {
      normalSums[at] /= length;
      normalSums[at + 1] /= length;
      normalSums[at + 2] /= length;
    }
  }
  return {
    normals: normalSums.subarray(0, outputCount * 3),
    indices: remapped,
    splitSources: splitSources?.subarray(0, splitCount),
    outputCount,
  };
}

export function sourceGeometry(source: SceneGeometry): THREE.BufferGeometry {
  const geometry = new THREE.BufferGeometry();
  const { normals, indices, splitSources, outputCount } = creasedNormals(source);
  if (splitSources) {
    const positions = new Float32Array(outputCount * 3);
    positions.set(source.positions);
    for (let split = 0; split < splitSources.length; split++) {
      const from = splitSources[split] * 3;
      const to = source.positions.length + split * 3;
      positions[to] = source.positions[from];
      positions[to + 1] = source.positions[from + 1];
      positions[to + 2] = source.positions[from + 2];
    }
    geometry.setAttribute("position", new THREE.BufferAttribute(positions, 3));
  } else {
    geometry.setAttribute("position", new THREE.Float32BufferAttribute(source.positions, 3));
  }
  geometry.setIndex(indices ? new THREE.BufferAttribute(indices, 1) : source.indices);
  geometry.setAttribute("normal", new THREE.BufferAttribute(normals, 3));
  if (source.vertex_colors) {
    const colors = new Float32Array(outputCount * 3);
    const color = new THREE.Color();
    for (let output = 0; output < outputCount; output++) {
      const vertex = output < source.positions.length / 3 ? output : splitSources![output - source.positions.length / 3];
      const at = vertex * 3;
      color.setRGB(source.vertex_colors[at], source.vertex_colors[at + 1], source.vertex_colors[at + 2], THREE.SRGBColorSpace);
      color.toArray(colors, output * 3);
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

const CORNER = new THREE.Vector3();

function expandByFace(box: THREE.Box3, { positions, indices }: SceneGeometry, face: number): void {
  for (let at = face * 3; at < face * 3 + 3; at++) {
    box.expandByPoint(CORNER.fromArray(positions, indices[at] * 3));
  }
}

export function partBox(scene: FormatScene, partIndex: number): THREE.Box3 {
  const box = new THREE.Box3();
  const source = scene.geometry;
  const part = scene.objects[partIndex];
  if (!source || !part) return box;
  const end = part.first_triangle + part.triangle_count;
  for (let face = part.first_triangle; face < end; face++) expandByFace(box, source, face);
  return box;
}

export function ownerBox(source: SceneGeometry, owners: Int32Array, owner: number): THREE.Box3 {
  const box = new THREE.Box3();
  owners.forEach((found, face) => { if (found === owner) expandByFace(box, source, face); });
  return box;
}

const BOX_EDGES = [0, 1, 1, 3, 3, 2, 2, 0, 4, 5, 5, 7, 7, 6, 6, 4, 0, 4, 1, 5, 2, 6, 3, 7];

export function boxEdges(boxes: readonly THREE.Box3[]): Float32Array {
  const drawn = boxes.filter((box) => !box.isEmpty());
  const positions = new Float32Array(drawn.length * BOX_EDGES.length * 3);
  let at = 0;
  for (const { min, max } of drawn) {
    for (const corner of BOX_EDGES) {
      positions[at++] = corner & 1 ? max.x : min.x;
      positions[at++] = corner & 2 ? max.y : min.y;
      positions[at++] = corner & 4 ? max.z : min.z;
    }
  }
  return positions;
}
