import type { PreviewMeshData } from "../types";

/** A flat sheet of separate triangles spanning 400 by 400 units, for unit and browser tests. */
export function sheetMesh(triangles: number, original = triangles, color?: [number, number, number]): PreviewMeshData {
  const columns = Math.ceil(Math.sqrt(triangles));
  const step = 400 / columns;
  const positions: number[] = [];
  for (let i = 0; i < triangles; i++) {
    const x = (i % columns) * step;
    const y = Math.floor(i / columns) * step;
    positions.push(x, y, 0, x + step, y, 0, x, y + step, 0);
  }
  return {
    original_triangle_count: original,
    preview_triangle_count: triangles,
    vertex_count: triangles * 3,
    decimated: original !== triangles,
    bbox_min: [0, 0, 0],
    bbox_max: [400, 400, 0],
    positions,
    normals: Array.from({ length: triangles * 3 }, () => [0, 0, 1]).flat(),
    indices: Array.from({ length: triangles * 3 }, (_, index) => index),
    ...(color ? { vertex_colors: Array.from({ length: triangles * 3 }, () => color).flat() } : {}),
  };
}

/** Pack a mesh the way the server's `format=binary` preview does. `metadata` overrides individual fields. */
export function encodePreview(mesh: PreviewMeshData, metadata: Record<string, unknown> = {}): ArrayBuffer {
  const { positions, normals, indices, vertex_colors: colors, ...fields } = mesh;
  const json = new TextEncoder().encode(JSON.stringify({
    schema: "talos.mesh-preview.v1", ...fields, has_vertex_colors: Boolean(colors), ...metadata,
  }));
  const start = Math.ceil((4 + json.length) / 4) * 4;
  const buffer = new ArrayBuffer(start + 4 * (positions.length + normals.length + indices.length + (colors?.length ?? 0)));
  const view = new DataView(buffer);
  view.setUint32(0, json.length, true);
  new Uint8Array(buffer).set(json, 4);
  let at = start;
  const floats = (values: ArrayLike<number>) => {
    for (let i = 0; i < values.length; i++, at += 4) view.setFloat32(at, values[i], true);
  };
  floats(positions);
  floats(normals);
  for (let i = 0; i < indices.length; i++, at += 4) view.setUint32(at, indices[i], true);
  floats(colors ?? []);
  return buffer;
}
