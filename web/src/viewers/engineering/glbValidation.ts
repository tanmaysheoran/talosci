import { GLB_LIMIT, integer, record } from "../../core/formatPreview";
import { imagePixels, TEXTURE_PIXELS } from "./images";

type Entry = Record<string, unknown>;
const MAX_VERTICES = 600_000;
const MAX_TRIANGLES = 200_000;
const COMPONENTS = new Map([[5120, 1], [5121, 1], [5122, 2], [5123, 2], [5125, 4], [5126, 4]]);
const VECTOR_SIZES = new Map([["SCALAR", 1], ["VEC2", 2], ["VEC3", 3], ["VEC4", 4]]);
const EXTENSIONS = new Set([
  "KHR_materials_unlit", "KHR_materials_clearcoat", "KHR_materials_ior", "KHR_materials_specular",
  "KHR_materials_sheen", "KHR_materials_emissive_strength", "KHR_texture_transform",
]);

function invalid(reason: string): never {
  throw new Error(`GLB preview: ${reason}.`);
}

function entries(value: unknown, max: number): Entry[] {
  if (value === undefined) return [];
  if (!Array.isArray(value) || value.length > max || !value.every(record)) invalid("invalid or oversized table");
  return value;
}

function number(value: unknown, max: number, min = 0): number {
  if (!integer(value, max) || value < min) invalid("invalid numeric reference or length");
  return value;
}

function tuple(value: unknown, size: number): void {
  if (value !== undefined && (!Array.isArray(value) || value.length !== size
    || !value.every((item) => typeof item === "number" && Number.isFinite(item) && Math.abs(item) <= 1e15))) {
    invalid("invalid node transform or accessor bounds");
  }
}

function inspectJson(root: Entry): void {
  const rejected = new Set(["uri", "sparse", "skins", "skin", "animations", "targets", "weights", "__proto__"]);
  const todo: { value: unknown; depth: number }[] = [{ value: root, depth: 0 }];
  let count = 0;
  while (todo.length) {
    const { value, depth } = todo.pop()!;
    if (++count > 250_000 || depth > 32) invalid("JSON structure exceeds the preview limit");
    if (Array.isArray(value)) {
      for (const item of value) todo.push({ value: item, depth: depth + 1 });
    } else if (record(value)) {
      for (const [key, child] of Object.entries(value)) {
        if (rejected.has(key)) invalid(`unsupported feature: ${key}`);
        if (key === "extensions" && (!record(child) || Object.keys(child).some((name) => !EXTENSIONS.has(name)))) {
          invalid("unsupported extension");
        }
        if ((key === "extensionsUsed" || key === "extensionsRequired")
          && (!Array.isArray(child) || child.some((name) => !EXTENSIONS.has(name)))) invalid("unsupported extension");
        todo.push({ value: child, depth: depth + 1 });
      }
    }
  }
}

function bufferViews(doc: Entry, bin: DataView) {
  const [buffer, extra] = entries(doc.buffers, 1);
  if (!buffer || extra) invalid("one embedded buffer is required");
  const bufferSize = number(buffer.byteLength, bin.byteLength, Math.max(1, bin.byteLength - 3));
  let bytes = 0;
  return entries(doc.bufferViews, 4096).map((item) => {
    const start = number(item.byteOffset ?? 0, bufferSize);
    const length = number(item.byteLength, bufferSize - start, 1);
    const stride = item.byteStride === undefined ? undefined : number(item.byteStride, 252, 4);
    bytes += length;
    if (item.buffer !== 0 || (stride !== undefined && stride % 4) || bytes > 2 * GLB_LIMIT) invalid("invalid buffer view budget");
    return { data: new DataView(bin.buffer, bin.byteOffset + start, length), stride };
  });
}

function readAccessors(doc: Entry, views: ReturnType<typeof bufferViews>) {
  let bytes = 0;
  return entries(doc.accessors, 4096).map((item) => {
    const view = views[number(item.bufferView, views.length - 1)];
    const component = number(item.componentType, 5126);
    const width = COMPONENTS.get(component);
    const size = typeof item.type === "string" && VECTOR_SIZES.get(item.type);
    if (!width || !size) invalid("unsupported accessor type");
    const offset = number(item.byteOffset ?? 0, view.data.byteLength);
    const count = number(item.count, MAX_VERTICES, 1);
    const packed = width * size;
    const stride = view.stride ?? packed;
    const length = (count - 1) * stride + packed;
    bytes += count * stride;
    if (stride < packed || offset % width || (view.data.byteOffset + offset) % width
      || (view.stride !== undefined && (offset % stride + packed > stride
        || Math.floor(offset / stride) * stride + count * stride > view.data.byteLength))
      || offset + length > view.data.byteLength || bytes > 2 * GLB_LIMIT) invalid("accessor exceeds its buffer or budget");
    if (item.normalized !== undefined && typeof item.normalized !== "boolean") invalid("invalid accessor normalization");
    tuple(item.min, size);
    tuple(item.max, size);
    if (component === 5126) {
      for (let i = 0; i < count; i++) {
        for (let j = 0; j < size; j++) {
          const sample = view.data.getFloat32(offset + i * stride + j * width, true);
          if (!Number.isFinite(sample) || Math.abs(sample) > 1e15) invalid("invalid floating-point vertex data");
        }
      }
    }
    return { count, width, size, stride, offset, data: view.data, component, normalized: item.normalized === true };
  });
}

function readMeshes(doc: Entry, accessors: ReturnType<typeof readAccessors>, materialCount: number) {
  let primitiveCount = 0;
  let indexReads = 0;
  return entries(doc.meshes, 1024).map((mesh) => entries(mesh.primitives, 128).map((primitive) => {
    if (++primitiveCount > 4096 || (primitive.mode ?? 4) !== 4 || !record(primitive.attributes)) invalid("only triangle surfaces are supported");
    const accessor = (value: unknown) => accessors[number(value, accessors.length - 1)];
    const positions = accessor(primitive.attributes.POSITION);
    if (positions.size !== 3 || positions.component !== 5126 || positions.normalized) invalid("invalid position accessor");
    for (const [key, value] of Object.entries(primitive.attributes)) {
      if (!/^(?:POSITION|NORMAL|TANGENT|TEXCOORD_[0-3]|COLOR_0)$/.test(key)) invalid("unsupported vertex attribute");
      const attribute = accessor(value);
      const size = key.startsWith("TEXCOORD_") ? 2 : key === "TANGENT" ? 4 : 3;
      if (attribute.count !== positions.count || (attribute.size !== size && !(key === "COLOR_0" && attribute.size === 4))) {
        invalid("inconsistent vertex attributes");
      }
    }
    if (primitive.material !== undefined) number(primitive.material, materialCount - 1);
    if (primitive.indices === undefined) {
      if (positions.count % 3) invalid("incomplete triangle");
      return { vertices: positions.count, triangles: positions.count / 3 };
    }
    const index = accessor(primitive.indices);
    indexReads += index.count;
    if (indexReads > MAX_TRIANGLES * 3 || index.size !== 1 || index.normalized || index.count % 3 || index.width !== index.stride
      || ![5121, 5123, 5125].includes(index.component)) invalid("invalid triangle indices or budget");
    for (let i = 0; i < index.count; i++) {
      const at = index.offset + i * index.stride;
      const point = index.width === 1 ? index.data.getUint8(at)
        : index.width === 2 ? index.data.getUint16(at, true) : index.data.getUint32(at, true);
      if (point >= positions.count) invalid("triangle index out of range");
    }
    return { vertices: positions.count, triangles: index.count / 3 };
  }));
}

function validateNodes(doc: Entry, meshes: ReturnType<typeof readMeshes>): void {
  let vertices = 0;
  let triangles = 0;
  const parents = new Set<number>();
  const nodes = entries(doc.nodes, 4096);
  const children = (value: unknown): number[] => {
    if (value === undefined) return [];
    if (!Array.isArray(value) || value.length > nodes.length) invalid("invalid scene hierarchy");
    return value.map((child) => number(child, nodes.length - 1));
  };
  const links = nodes.map((node) => {
    tuple(node.matrix, 16);
    tuple(node.translation, 3);
    tuple(node.rotation, 4);
    tuple(node.scale, 3);
    if (node.mesh !== undefined) {
      for (const mesh of meshes[number(node.mesh, meshes.length - 1)]) {
        triangles += mesh.triangles;
        vertices += mesh.vertices;
      }
    }
    const links = children(node.children);
    for (const child of links) {
      if (parents.has(child)) invalid("node has multiple parents");
      parents.add(child);
    }
    return links;
  });
  const visited = new Set<number>();
  const visit = (index: number, depth: number) => {
    if (depth > 64 || visited.has(index)) invalid("cyclic or deep scene hierarchy");
    visited.add(index);
    for (const child of links[index]) visit(child, depth + 1);
  };
  nodes.forEach((_, index) => { if (!parents.has(index)) visit(index, 0); });
  if (visited.size !== nodes.length) invalid("cyclic scene hierarchy");
  const scenes = entries(doc.scenes, 16);
  number(doc.scene ?? 0, scenes.length - 1);
  for (const scene of scenes) {
    const roots = children(scene.nodes);
    if (new Set(roots).size !== roots.length || roots.some((root) => parents.has(root))) invalid("invalid scene roots");
  }
  if (!triangles || triangles > MAX_TRIANGLES || vertices > MAX_VERTICES) invalid("triangle or vertex budget exceeded");
}

function validateTextures(doc: Entry, views: ReturnType<typeof bufferViews>): void {
  const imageSizes = entries(doc.images, 32).map((image) => {
    const view = views[number(image.bufferView, views.length - 1)];
    return imagePixels(view.data, image.mimeType);
  });
  const samplers = entries(doc.samplers, 32);
  let pixels = 0;
  for (const texture of entries(doc.textures, 64)) {
    if (texture.sampler !== undefined) number(texture.sampler, samplers.length - 1);
    pixels += imageSizes[number(texture.source, imageSizes.length - 1)];
  }
  if (pixels > TEXTURE_PIXELS || imageSizes.reduce((sum, size) => sum + size, 0) > TEXTURE_PIXELS) invalid("decoded texture budget exceeded");
}

export function validateGlb(buffer: ArrayBuffer): void {
  if (buffer.byteLength < 28 || buffer.byteLength > GLB_LIMIT) invalid("invalid container size");
  const header = new DataView(buffer);
  if (header.getUint32(0, true) !== 0x46546c67 || header.getUint32(4, true) !== 2
    || header.getUint32(8, true) !== buffer.byteLength || header.getUint32(16, true) !== 0x4e4f534a) invalid("invalid GLB 2 container");
  const jsonLength = number(header.getUint32(12, true), Math.min(2 * 1024 * 1024, buffer.byteLength - 28), 4);
  const at = 20 + jsonLength;
  if (jsonLength % 4 || header.getUint32(at + 4, true) !== 0x004e4942
    || header.getUint32(at, true) !== buffer.byteLength - at - 8 || buffer.byteLength % 4) invalid("invalid embedded binary chunk");
  const doc: unknown = JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(new Uint8Array(buffer, 20, jsonLength)));
  if (!record(doc) || !record(doc.asset) || doc.asset.version !== "2.0") invalid("invalid glTF version");
  inspectJson(doc);
  const views = bufferViews(doc, new DataView(buffer, at + 8));
  validateTextures(doc, views);
  const accessors = readAccessors(doc, views);
  validateNodes(doc, readMeshes(doc, accessors, entries(doc.materials, 1024).length));
}
