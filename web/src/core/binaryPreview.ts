import type { PreviewMeshData } from "../types";

/** Largest triangle budget accepted by the server's binary preview route. */
export const MAX_PREVIEW_TRIANGLES = 2_000_000;

const MAX_METADATA_BYTES = 64 * 1024;

function invalid(reason: string): never {
  throw new Error(`The server returned an invalid mesh preview: ${reason}.`);
}

function count(meta: Record<string, unknown>, name: string, max: number): number {
  const value = meta[name];
  if (!Number.isSafeInteger(value) || (value as number) < 0 || (value as number) > max) invalid(`bad ${name}`);
  return value as number;
}

function flag(meta: Record<string, unknown>, name: string): boolean {
  const value = meta[name];
  if (typeof value !== "boolean") invalid(`bad ${name}`);
  return value as boolean;
}

function corner(meta: Record<string, unknown>, name: string): [number, number, number] {
  const value = meta[name];
  if (!Array.isArray(value) || value.length !== 3 || !value.every(Number.isFinite)) invalid(`bad ${name}`);
  return value as [number, number, number];
}

function parseMetadata(bytes: Uint8Array): Record<string, unknown> {
  let value: unknown;
  try {
    value = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(bytes));
  } catch {
    invalid("unreadable metadata");
  }
  if (typeof value !== "object" || value === null || Array.isArray(value)) invalid("unreadable metadata");
  return value as Record<string, unknown>;
}

function requireFinite(values: Float32Array, name: string) {
  for (let i = 0; i < values.length; i++) if (!Number.isFinite(values[i])) invalid(`non-finite ${name}`);
}

/**
 * Decode the packed little-endian preview payload. The returned arrays are views over `buffer`.
 * Throws when any length, index or value is inconsistent with the metadata.
 */
export function decodeBinaryPreview(buffer: ArrayBuffer): PreviewMeshData {
  if (buffer.byteLength < 4) invalid("missing header");
  const metadataBytes = new DataView(buffer).getUint32(0, true);
  if (metadataBytes === 0 || metadataBytes > MAX_METADATA_BYTES || 4 + metadataBytes > buffer.byteLength) {
    invalid("bad metadata length");
  }
  const meta = parseMetadata(new Uint8Array(buffer, 4, metadataBytes));
  if ("schema" in meta && meta.schema !== "talos.mesh-preview.v1") invalid("unsupported schema");
  const triangles = count(meta, "preview_triangle_count", MAX_PREVIEW_TRIANGLES);
  const vertices = count(meta, "vertex_count", MAX_PREVIEW_TRIANGLES * 3);
  const original = count(meta, "original_triangle_count", Number.MAX_SAFE_INTEGER);
  const decimated = flag(meta, "decimated");
  const colored = flag(meta, "has_vertex_colors");
  const bbox_min = corner(meta, "bbox_min");
  const bbox_max = corner(meta, "bbox_max");
  if (triangles > original) invalid("inconsistent triangle counts");
  if (bbox_min.some((low, axis) => low > bbox_max[axis])) invalid("inverted bounds");

  const start = Math.ceil((4 + metadataBytes) / 4) * 4;
  const expected = start + vertices * 12 * (colored ? 3 : 2) + triangles * 12;
  if (buffer.byteLength !== expected) invalid("unexpected payload length");
  const padding = new Uint8Array(buffer, 4 + metadataBytes, start - 4 - metadataBytes);
  if (padding.some((byte) => byte !== 0)) invalid("bad padding");

  const positions = new Float32Array(buffer, start, vertices * 3);
  const normals = new Float32Array(buffer, start + vertices * 12, vertices * 3);
  const indices = new Uint32Array(buffer, start + vertices * 24, triangles * 3);
  requireFinite(positions, "positions");
  requireFinite(normals, "normals");
  for (let i = 0; i < indices.length; i++) if (indices[i] >= vertices) invalid("index out of range");

  const mesh: PreviewMeshData = {
    original_triangle_count: original,
    preview_triangle_count: triangles,
    vertex_count: vertices,
    decimated,
    bbox_min,
    bbox_max,
    positions,
    normals,
    indices,
  };
  if (colored) {
    const colors = new Float32Array(buffer, start + vertices * 24 + triangles * 12, vertices * 3);
    for (let i = 0; i < colors.length; i++) if (!(colors[i] >= 0 && colors[i] <= 1)) invalid("color out of range");
    mesh.vertex_colors = colors;
  }
  return mesh;
}
