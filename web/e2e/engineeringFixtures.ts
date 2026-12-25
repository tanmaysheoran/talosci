export function previewPng(): Uint8Array<ArrayBuffer> {
  return Uint8Array.from(atob("iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAEklEQVR4nGP4z8DAsO8/CAMJACZWBXlxvS+wAAAAAElFTkSuQmCC"),
    (character) => character.charCodeAt(0));
}

function concat(...chunks: Uint8Array[]): Uint8Array<ArrayBuffer> {
  const out = new Uint8Array(chunks.reduce((length, chunk) => length + chunk.length, 0));
  let offset = 0;
  for (const chunk of chunks) {
    out.set(chunk, offset);
    offset += chunk.length;
  }
  return out;
}

function padded(bytes: Uint8Array, fill: number) {
  return concat(bytes, new Uint8Array((4 - bytes.length % 4) % 4).fill(fill));
}

function packGlb(doc: object, body: Uint8Array): Uint8Array<ArrayBuffer> {
  const json = padded(new TextEncoder().encode(JSON.stringify(doc)), 0x20);
  const header = new Uint8Array(20);
  const view = new DataView(header.buffer);
  const binHeader = new Uint8Array(8);
  view.setUint32(0, 0x46546c67, true);
  view.setUint32(4, 2, true);
  view.setUint32(8, 28 + json.length + body.length, true);
  view.setUint32(12, json.length, true);
  view.setUint32(16, 0x4e4f534a, true);
  const binView = new DataView(binHeader.buffer);
  binView.setUint32(0, body.length, true);
  binView.setUint32(4, 0x004e4942, true);
  return concat(header, json, binHeader, body);
}

export type Triple = [number, number, number];

export function boxMesh(half: Triple) {
  return {
    positions: Array.from({ length: 8 }, (_, corner) =>
      half.map((extent, axis) => corner >> axis & 1 ? extent : -extent)).flat(),
    indices: [
      0, 4, 6, 0, 6, 2, 1, 3, 7, 1, 7, 5,
      0, 1, 5, 0, 5, 4, 2, 6, 7, 2, 7, 3,
      0, 2, 3, 0, 3, 1, 4, 5, 7, 4, 7, 6,
    ],
  };
}

export function boxGlbWithoutNormals(half: Triple, srgb: Triple, unlit = true): Uint8Array<ArrayBuffer> {
  const { positions, indices } = boxMesh(half);
  const vertices = new Uint8Array(positions.length * 4);
  const floats = new DataView(vertices.buffer);
  positions.forEach((n, i) => floats.setFloat32(4 * i, n, true));
  const linear = srgb.map((byte) => {
    const value = byte / 255;
    return value <= 0.04045 ? value / 12.92 : ((value + 0.055) / 1.055) ** 2.4;
  });
  return packGlb({
    asset: { version: "2.0" },
    ...(unlit ? { extensionsUsed: ["KHR_materials_unlit"] } : {}),
    scene: 0, scenes: [{ nodes: [0] }],
    nodes: [{ name: "Box", mesh: 0 }],
    meshes: [{ primitives: [{ attributes: { POSITION: 0 }, indices: 1, material: 0 }] }],
    accessors: [
      { bufferView: 0, componentType: 5126, type: "VEC3", count: 8, min: half.map((extent) => -extent), max: half },
      { bufferView: 1, componentType: 5121, type: "SCALAR", count: indices.length },
    ],
    buffers: [{ byteLength: vertices.length + indices.length }],
    bufferViews: [
      { buffer: 0, byteOffset: 0, byteLength: vertices.length },
      { buffer: 0, byteOffset: vertices.length, byteLength: indices.length },
    ],
    materials: [{
      name: "Authored color", pbrMetallicRoughness: { baseColorFactor: [...linear, 1], metallicFactor: 0 },
      ...(unlit ? { extensions: { KHR_materials_unlit: {} } } : {}),
    }],
  }, padded(concat(vertices, Uint8Array.from(indices)), 0));
}

export function texturedGlb(unsafeUri?: string): Uint8Array<ArrayBuffer> {
  const png = previewPng();
  const bin = new Uint8Array(80 + png.byteLength);
  const floats = new DataView(bin.buffer);
  const positions = [-1, -1, 0, 1, -1, 0, 1, 1, 0, -1, 1, 0];
  const uv = [0, 0, 1, 0, 1, 1, 0, 1];
  positions.forEach((n, i) => floats.setFloat32(4 * i, n, true));
  uv.forEach((n, i) => floats.setFloat32(48 + 4 * i, n, true));
  bin.set(png, 80);
  const indices = Uint8Array.of(0, 1, 2, 0, 2, 3);
  const body = padded(concat(bin, indices), 0);
  const doc = {
    asset: { version: "2.0" },
    scene: 0, scenes: [{ nodes: [0] }],
    nodes: [{ name: "Textured plate", mesh: 0 }],
    meshes: [{ primitives: [{ attributes: { POSITION: 0, TEXCOORD_0: 1 }, indices: 2, material: 0 }] }],
    accessors: [
      { bufferView: 0, componentType: 5126, type: "VEC3", count: 4, min: [-1, -1, 0], max: [1, 1, 0] },
      { bufferView: 1, componentType: 5126, type: "VEC2", count: 4 },
      { bufferView: 3, componentType: 5121, type: "SCALAR", count: 6 },
    ],
    buffers: [{ byteLength: bin.length + indices.length }],
    bufferViews: [
      { buffer: 0, byteOffset: 0, byteLength: 48 },
      { buffer: 0, byteOffset: 48, byteLength: 32 },
      { buffer: 0, byteOffset: 80, byteLength: png.length },
      { buffer: 0, byteOffset: bin.length, byteLength: indices.length },
    ],
    materials: [{ name: "Painted composite", pbrMetallicRoughness: {
      baseColorTexture: { index: 0 }, metallicFactor: 0.2, roughnessFactor: 0.65,
    } }],
    textures: [{ source: 0, sampler: 0 }],
    samplers: [{ minFilter: 9728, magFilter: 9728 }],
    images: [unsafeUri ? { uri: unsafeUri } : { bufferView: 2, mimeType: "image/png" }],
  };
  return packGlb(doc, body);
}
