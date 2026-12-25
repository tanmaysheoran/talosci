import type { BufferGeometry, Material, Mesh } from "three";
import type { ApiClient } from "../../core/api";
import type { FileResource } from "../../core/registry";
import type { PreviewMeshData } from "../../types";
import { INVALID, MAX_TRIANGLES, MAX_VERTICES, NO_FACES, scanPly, TOO_COMPLEX, type PlyScan } from "./plyScan";

export const MAX_PREVIEW_BYTES = 50 * 1024 * 1024;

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

/** Give every triangle its own vertices so neighboring faces can have different colors. */
function splitByFaceColor(mesh: PreviewMeshData, { values, triangleFaces }: NonNullable<PlyScan["faceColors"]>): PreviewMeshData {
  const corners = mesh.indices.length;
  if (triangleFaces.length !== corners / 3) return mesh;
  const positions = new Float32Array(corners * 3);
  const normals = new Float32Array(corners * 3);
  const colors = new Float32Array(corners * 3);
  for (let corner = 0; corner < corners; corner++) {
    const vertex = mesh.indices[corner];
    const face = triangleFaces[Math.floor(corner / 3)];
    for (let axis = 0; axis < 3; axis++) {
      positions[corner * 3 + axis] = mesh.positions[vertex * 3 + axis];
      normals[corner * 3 + axis] = mesh.normals[vertex * 3 + axis];
      colors[corner * 3 + axis] = values[face * 3 + axis];
    }
  }
  return {
    ...mesh,
    positions,
    normals,
    vertex_colors: colors,
    vertex_count: corners,
    indices: Uint32Array.from({ length: corners }, (_, index) => index),
  };
}

async function parsePly(data: Blob): Promise<PreviewMeshData> {
  const buffer = await data.arrayBuffer();
  const { fans, vertexColors, faceColors } = scanPly(buffer);
  const { PLYLoader } = await import("three/examples/jsm/loaders/PLYLoader.js");
  const loader = new PLYLoader();
  loader.setPropertyNameMapping({ red: "_", diffuse_red: "_", r: "_", diffuse_r: "_", texcoord: "_" });
  const geometry = loader.parse(buffer);
  try {
    const mesh = toPreview(geometry, Array.from(geometry.getIndex()?.array ?? []).concat(fans));
    if (vertexColors?.length === mesh.positions.length) return { ...mesh, vertex_colors: vertexColors };
    return faceColors ? splitByFaceColor(mesh, faceColors) : mesh;
  } finally {
    geometry.dispose();
  }
}

async function parseObj(data: Blob): Promise<PreviewMeshData> {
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
      positions: Float32Array.from(mesh.positions, resize),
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
