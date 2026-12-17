import type { BufferGeometry, Material, Mesh } from "three";
import type { ApiClient } from "../../core/api";
import type { FileResource } from "../../core/registry";
import type { PreviewMeshData } from "../../types";

export const MAX_PREVIEW_BYTES = 50 * 1024 * 1024;
const MAX_TRIANGLES = 500_000;
const MAX_VERTICES = 1_500_000;
const MAX_PLY_HEADER = 64 * 1024;

const NO_FACES = "This file contains no polygon faces to preview.";
const INVALID = "This file contains non-finite coordinates or invalid vertex references.";
const TOO_COMPLEX = "This model has too much geometry for an in-browser preview.";

type Reader = (view: DataView, at: number, little: boolean) => number;
const int8: [number, Reader] = [1, (view, at) => view.getInt8(at)];
const uint8: [number, Reader] = [1, (view, at) => view.getUint8(at)];
const int16: [number, Reader] = [2, (view, at, little) => view.getInt16(at, little)];
const uint16: [number, Reader] = [2, (view, at, little) => view.getUint16(at, little)];
const int32: [number, Reader] = [4, (view, at, little) => view.getInt32(at, little)];
const uint32: [number, Reader] = [4, (view, at, little) => view.getUint32(at, little)];
const float32: [number, Reader] = [4, (view, at, little) => view.getFloat32(at, little)];
const float64: [number, Reader] = [8, (view, at, little) => view.getFloat64(at, little)];
const PLY_TYPES: Record<string, [number, Reader]> = {
  int8, uint8, int16, uint16, int32, uint32, float32, float64,
  char: int8, uchar: uint8, short: int16, ushort: uint16, int: int32, uint: uint32, float: float32, double: float64,
};

interface PlyElement {
  name: string;
  count: number;
  properties: { name: string; type: string; countType?: string }[];
}

function parsePlyHeader(buffer: ArrayBuffer) {
  const head = new TextDecoder("latin1").decode(new Uint8Array(buffer, 0, Math.min(buffer.byteLength, MAX_PLY_HEADER)));
  const match = /^ply(?=[\r\n])([\s\S]*?[\r\n])end_header[\r\n]/.exec(head);
  if (!match) throw new Error("This file does not have a valid PLY header.");
  let format = "";
  const elements: PlyElement[] = [];
  for (const line of match[1].split(/[\r\n]+/)) {
    const words = line.trim().split(/\s+/);
    if (words[0] === "format") format = words[1];
    else if (words[0] === "element") elements.push({ name: words[1], count: Number(words[2]), properties: [] });
    else if (words[0] === "property") elements.at(-1)?.properties.push(words[1] === "list"
      ? { countType: words[2], type: words[3], name: words[4] }
      : { type: words[1], name: words[2] });
  }
  const valid = ["ascii", "binary_little_endian", "binary_big_endian"].includes(format)
    && elements.every(({ count, properties }) => Number.isInteger(count) && count >= 0 && count <= buffer.byteLength
      && (count === 0 || properties.length > 0)
      && properties.every(({ type, countType }) => Object.hasOwn(PLY_TYPES, type)
        && (countType === undefined || Object.hasOwn(PLY_TYPES, countType))));
  if (!valid) throw new Error("This file does not have a valid PLY header.");
  // Match PLYLoader: the body follows CRLF only when the whole header uses it.
  return { format, elements, bodyStart: match[0].length + (head.startsWith("ply\r\n") ? 1 : 0) };
}

/**
 * Bound and check the faces before PLYLoader expands them. The loader silently drops
 * polygons with more than four sides, so those are returned here as triangle fans.
 */
function scanPlyFaces(buffer: ArrayBuffer): number[] {
  const { format, elements, bodyStart } = parsePlyHeader(buffer);
  const vertices = elements.find(({ name }) => name === "vertex")?.count ?? 0;
  if (vertices > MAX_VERTICES) throw new Error(TOO_COMPLEX);
  const view = new DataView(buffer, bodyStart);
  const tokens = format === "ascii"
    ? new TextDecoder().decode(new Uint8Array(buffer, bodyStart)).matchAll(/\S+/g)
    : null;
  let at = 0;
  const read = (type: string) => {
    if (tokens) {
      const token = tokens.next();
      if (token.done) throw new Error("This PLY file is truncated.");
      return Number(token.value[0]);
    }
    const [size, reader] = PLY_TYPES[type];
    if (at + size > view.byteLength) throw new Error("This PLY file is truncated.");
    const value = reader(view, at, format === "binary_little_endian");
    at += size;
    return value;
  };
  const fans: number[] = [];
  let triangles = 0;
  for (const { name, count, properties } of elements) {
    for (let i = 0; i < count; i++) {
      for (const property of properties) {
        if (property.countType === undefined) {
          read(property.type);
          continue;
        }
        const length = read(property.countType);
        if (!Number.isInteger(length) || length < 0) throw new Error("This PLY file has an invalid list.");
        const isFace = name === "face" && ["vertex_indices", "vertex_index"].includes(property.name);
        if (isFace) triangles += Math.max(0, length - 2);
        if (triangles > MAX_TRIANGLES) throw new Error(TOO_COMPLEX);
        const polygon: number[] = [];
        for (let j = 0; j < length; j++) {
          const index = read(property.type);
          if (!isFace) continue;
          if (!Number.isInteger(index) || index < 0 || index >= vertices) throw new Error(INVALID);
          if (length > 4) polygon.push(index);
        }
        for (let j = 2; j < polygon.length; j++) fans.push(polygon[0], polygon[j - 1], polygon[j]);
      }
    }
  }
  if (!triangles) throw new Error(NO_FACES);
  return fans;
}

function validate(positions: ArrayLike<number>, indices: ArrayLike<number>) {
  const vertices = positions.length / 3;
  if (!vertices || !indices.length) throw new Error(NO_FACES);
  if (!Number.isInteger(vertices) || indices.length % 3) throw new Error(INVALID);
  for (let i = 0; i < positions.length; i++) if (!Number.isFinite(positions[i])) throw new Error(INVALID);
  for (let i = 0; i < indices.length; i++) {
    if (!Number.isInteger(indices[i]) || indices[i] < 0 || indices[i] >= vertices) throw new Error(INVALID);
  }
}

function toPreview(geometry: BufferGeometry, indices: number[]): PreviewMeshData {
  const position = geometry.getAttribute("position");
  validate(position.array, indices);
  geometry.setIndex(indices);
  const normal = geometry.getAttribute("normal");
  if (!normal || normal.count !== position.count || !Array.prototype.every.call(normal.array, Number.isFinite)) {
    geometry.deleteAttribute("normal");
    geometry.computeVertexNormals();
  }
  geometry.computeBoundingBox();
  return {
    positions: Array.from(position.array),
    normals: Array.from(geometry.getAttribute("normal").array),
    indices,
    vertex_count: position.count,
    preview_triangle_count: indices.length / 3,
    original_triangle_count: indices.length / 3,
    decimated: false,
    bbox_min: geometry.boundingBox!.min.toArray(),
    bbox_max: geometry.boundingBox!.max.toArray(),
  };
}

async function parsePly(data: Blob): Promise<PreviewMeshData> {
  const buffer = await data.arrayBuffer();
  const fans = scanPlyFaces(buffer);
  const { PLYLoader } = await import("three/examples/jsm/loaders/PLYLoader.js");
  const loader = new PLYLoader();
  // Colors and face UVs are not displayed; hiding them keeps the loader's output indexed.
  loader.setPropertyNameMapping({ red: "_", diffuse_red: "_", r: "_", diffuse_r: "_", texcoord: "_" });
  const geometry = loader.parse(buffer);
  try {
    return toPreview(geometry, Array.from(geometry.getIndex()?.array ?? []).concat(fans));
  } finally {
    geometry.dispose();
  }
}

async function parseObj(data: Blob): Promise<PreviewMeshData> {
  // Keep only surface data. Groups and materials would split the mesh, and a line or point
  // element makes OBJLoader turn its whole group, faces included, into a non-mesh object.
  const text = (await data.text())
    .replace(/\\\r?\n/g, " ")
    .replace(/#.*$/gm, "")
    .replace(/^(?![ \t]*(?:v|vn|vt|f)[ \t]).*$/gm, "");
  let vertices = 0;
  let triangles = 0;
  for (const [, keyword, values] of text.matchAll(/^[ \t]*(v|f)[ \t]+(.*)$/gm)) {
    if (keyword === "v") vertices++;
    else triangles += Math.max(0, values.trim().split(/\s+/).length - 2);
    if (vertices > MAX_VERTICES || triangles > MAX_TRIANGLES) throw new Error(TOO_COMPLEX);
  }
  if (!triangles) throw new Error(NO_FACES);
  const { OBJLoader } = await import("three/examples/jsm/loaders/OBJLoader.js");
  const mesh = new OBJLoader().parse(text).children[0] as Mesh<BufferGeometry, Material>;
  try {
    // OBJLoader output is non-indexed. Missing vertices become NaN and fail validation.
    return toPreview(mesh.geometry, Array.from({ length: triangles * 3 }, (_, i) => i));
  } finally {
    mesh.geometry.dispose();
    mesh.material.dispose();
  }
}

/** Viewport3D's camera limits suit models 100–2,000 units in radius, so scale others by a power of ten. */
export function fitViewport(mesh: PreviewMeshData): { mesh: PreviewMeshData; scale: number } {
  const radius = Math.hypot(...mesh.bbox_max.map((value, axis) => value - mesh.bbox_min[axis])) / 2;
  if (!Number.isFinite(radius) || radius <= 0) throw new Error("This model has no measurable extent to preview.");
  let scale = 1;
  if (radius < 100) scale = 10 ** Math.ceil(Math.log10(100 / radius));
  else if (radius > 2000) scale = 10 ** -Math.ceil(Math.log10(radius / 2000));
  if (scale === 1) return { mesh, scale };
  const resize = (value: number) => value * scale;
  return {
    scale,
    mesh: {
      ...mesh,
      positions: mesh.positions.map(resize),
      bbox_min: mesh.bbox_min.map(resize) as PreviewMeshData["bbox_min"],
      bbox_max: mesh.bbox_max.map(resize) as PreviewMeshData["bbox_max"],
    },
  };
}

export async function loadModel(
  client: Pick<ApiClient, "meshPreview">,
  repo: string,
  { rev, path, file }: Pick<FileResource, "rev" | "path" | "file">,
) {
  if (file.kind === "ugrid") {
    const preview = await client.meshPreview(repo, rev, path);
    if (!preview) throw new Error("A surface preview is unavailable for this UGRID file.");
    validate(preview.positions, preview.indices);
    return fitViewport(preview);
  }
  if (file.data.size > MAX_PREVIEW_BYTES) {
    throw new Error(`This file exceeds the ${MAX_PREVIEW_BYTES / 1024 / 1024} MB in-browser preview limit.`);
  }
  if (file.kind === "ply") return fitViewport(await parsePly(file.data));
  if (file.kind === "obj") return fitViewport(await parseObj(file.data));
  throw new Error("This model format cannot be previewed.");
}
