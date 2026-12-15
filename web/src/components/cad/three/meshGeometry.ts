import * as THREE from "three";
import type { MeshGeomDiff, PreviewMeshData, SurfaceFieldMesh } from "../../../types";

export type FieldPalette = "diverging" | "viridis";

export function scalarFieldToRgb(
  tRaw: number,
  palette: FieldPalette = "diverging",
): [number, number, number] {
  const t = Math.max(0, Math.min(1, Number.isFinite(tRaw) ? tRaw : 0.5));
  const stops: Array<[number, [number, number, number]]> =
    palette === "diverging"
      ? [
          [0.0, [0.11, 0.25, 0.78]], // suction blue
          [0.25, [0.22, 0.62, 0.92]],
          [0.5, [0.94, 0.95, 0.96]], // neutral Cp=0
          [0.75, [0.96, 0.55, 0.24]],
          [1.0, [0.78, 0.14, 0.18]], // stagnation red
        ]
      : [
          [0.0, [0.16, 0.05, 0.34]], // deep violet
          [0.33, [0.13, 0.42, 0.56]], // teal
          [0.66, [0.28, 0.76, 0.44]], // emerald
          [1.0, [0.98, 0.9, 0.15]], // bright yellow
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

export function buildScalarFieldGeometry(
  mesh: SurfaceFieldMesh,
  fieldKey: string,
  palette: FieldPalette,
): {
  geometry: THREE.BufferGeometry;
  vertexValues: Float32Array;
  min: number;
  max: number;
} {
  const geom = new THREE.BufferGeometry();
  const pos = new Float32Array(mesh.positions);
  const idx = new Uint32Array(mesh.indices);
  geom.setAttribute("position", new THREE.BufferAttribute(pos, 3));
  geom.setIndex(new THREE.BufferAttribute(idx, 1));
  geom.computeVertexNormals();

  const vCount = Math.floor(pos.length / 3);
  const scalar = mesh.fields[fieldKey];
  const min = scalar ? scalar.min : 0;
  const max = scalar ? scalar.max : 1;
  const span = Math.max(max - min, 1e-6);
  const vertexValues = new Float32Array(vCount);
  const colors = new Float32Array(vCount * 3);

  for (let v = 0; v < vCount; v++) {
    const val = scalar && v < scalar.values.length ? scalar.values[v] : 0;
    vertexValues[v] = val;
    const t = (val - min) / span;
    const [r, g, b] = scalarFieldToRgb(t, palette);
    colors[v * 3] = r;
    colors[v * 3 + 1] = g;
    colors[v * 3 + 2] = b;
  }

  geom.setAttribute("color", new THREE.BufferAttribute(colors, 3));
  geom.computeBoundingBox();
  geom.computeBoundingSphere();
  return { geometry: geom, vertexValues, min, max };
}

export function deviationToRgb(
  tRaw: number,
  unchangedRgb: [number, number, number],
): [number, number, number] {
  const t = Math.max(0, Math.min(1, tRaw));
  if (t <= 0.002) {
    return unchangedRgb;
  }
  const stops: Array<[number, [number, number, number]]> = [
    [0.0, [0.15, 0.39, 0.92]], // cobalt
    [0.32, [0.06, 0.72, 0.51]], // emerald
    [0.65, [0.96, 0.62, 0.04]], // amber
    [1.0, [0.94, 0.27, 0.27]], // crimson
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
  return [0.94, 0.27, 0.27];
}

export function buildBufferGeometry(
  mesh: PreviewMeshData,
  baseMeshForCompare: PreviewMeshData | null,
  meshDiff: MeshGeomDiff | null,
  computeHeatmap: boolean,
  unchangedRgb: [number, number, number],
): { geometry: THREE.BufferGeometry; vertexDevs: Float32Array | null } {
  const geom = new THREE.BufferGeometry();
  const pos = new Float32Array(mesh.positions);
  const idx = new Uint32Array(mesh.indices);
  geom.setAttribute("position", new THREE.BufferAttribute(pos, 3));
  geom.setIndex(new THREE.BufferAttribute(idx, 1));

  if (mesh.normals && mesh.normals.length === mesh.positions.length) {
    geom.setAttribute("normal", new THREE.BufferAttribute(new Float32Array(mesh.normals), 3));
  } else {
    geom.computeVertexNormals();
  }

  let vertexDevs: Float32Array | null = null;

  if (computeHeatmap) {
    const vCount = pos.length / 3;
    const devs = new Float32Array(vCount);
    const colors = new Float32Array(vCount * 3);
    const maxDev = Math.max(meshDiff?.max_dev_mm ?? 0, 1e-4);
    const samples = meshDiff?.heatmap_samples ?? [];

    const baseVertSet = new Set<string>();
    if (baseMeshForCompare && baseMeshForCompare.positions.length > 0) {
      const bp = baseMeshForCompare.positions;
      for (let i = 0; i < bp.length; i += 3) {
        baseVertSet.add(
          `${Math.round(bp[i] * 20)},${Math.round(bp[i + 1] * 20)},${Math.round(bp[i + 2] * 20)}`,
        );
      }
    }

    const cellSize = Math.max(
      12,
      Math.max(
        mesh.bbox_max[0] - mesh.bbox_min[0],
        mesh.bbox_max[1] - mesh.bbox_min[1],
        mesh.bbox_max[2] - mesh.bbox_min[2],
      ) / 28,
    );
    const invCell = 1 / cellSize;
    const grid = new Map<string, number[]>();
    for (let s = 0; s < samples.length; s++) {
      const pt = samples[s][0];
      const key = `${Math.floor(pt[0] * invCell)},${Math.floor(pt[1] * invCell)},${Math.floor(pt[2] * invCell)}`;
      let arr = grid.get(key);
      if (!arr) {
        arr = [];
        grid.set(key, arr);
      }
      arr.push(s);
    }

    const cMin = meshDiff?.change_bbox_min ?? null;
    const cMax = meshDiff?.change_bbox_max ?? null;
    const pad = 2.0;

    for (let v = 0; v < vCount; v++) {
      const x = pos[v * 3];
      const y = pos[v * 3 + 1];
      const z = pos[v * 3 + 2];

      let dev = 0;
      if (meshDiff && !meshDiff.geometry_identical && samples.length > 0) {
        const keyBase = `${Math.round(x * 20)},${Math.round(y * 20)},${Math.round(z * 20)}`;
        const insideChangeBox =
          !cMin ||
          !cMax ||
          (x >= cMin[0] - pad &&
            x <= cMax[0] + pad &&
            y >= cMin[1] - pad &&
            y <= cMax[1] + pad &&
            z >= cMin[2] - pad &&
            z <= cMax[2] + pad);

        if (!baseVertSet.has(keyBase) && insideChangeBox) {
          const gx = Math.floor(x * invCell);
          const gy = Math.floor(y * invCell);
          const gz = Math.floor(z * invCell);
          let bestD2 = Infinity;
          let bestDev = 0;

          for (let dx = -1; dx <= 1; dx++) {
            for (let dy = -1; dy <= 1; dy++) {
              for (let dz = -1; dz <= 1; dz++) {
                const bucket = grid.get(`${gx + dx},${gy + dy},${gz + dz}`);
                if (!bucket) continue;
                for (let bi = 0; bi < bucket.length; bi++) {
                  const sIdx = bucket[bi];
                  const sp = samples[sIdx][0];
                  const d2 =
                    (x - sp[0]) * (x - sp[0]) +
                    (y - sp[1]) * (y - sp[1]) +
                    (z - sp[2]) * (z - sp[2]);
                  if (d2 < bestD2) {
                    bestD2 = d2;
                    bestDev = samples[sIdx][1];
                  }
                }
              }
            }
          }

          if (bestD2 === Infinity) {
            const step = Math.max(1, Math.floor(samples.length / 256));
            for (let s = 0; s < samples.length; s += step) {
              const sp = samples[s][0];
              const d2 =
                (x - sp[0]) * (x - sp[0]) +
                (y - sp[1]) * (y - sp[1]) +
                (z - sp[2]) * (z - sp[2]);
              if (d2 < bestD2) {
                bestD2 = d2;
                bestDev = samples[s][1];
              }
            }
          }
          dev = bestDev;
        }
      }

      devs[v] = dev;
      const [r, g, b] = deviationToRgb(dev / maxDev, unchangedRgb);
      colors[v * 3] = r;
      colors[v * 3 + 1] = g;
      colors[v * 3 + 2] = b;
    }

    geom.setAttribute("color", new THREE.BufferAttribute(colors, 3));
    vertexDevs = devs;
  }

  geom.computeBoundingBox();
  geom.computeBoundingSphere();
  return { geometry: geom, vertexDevs };
}
