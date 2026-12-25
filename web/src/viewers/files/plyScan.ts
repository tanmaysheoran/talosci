export const MAX_TRIANGLES = 500_000;
export const MAX_VERTICES = 1_500_000;
const MAX_PLY_HEADER = 64 * 1024;

export const NO_FACES = "This file contains no polygon faces to preview.";
export const INVALID = "This file contains non-finite coordinates or invalid vertex references.";
export const TOO_COMPLEX = "This model has too much geometry for an in-browser preview.";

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

const COLOR_MAX = new Map([[uint8, 255], [uint16, 65_535], [float32, 1], [float64, 1]]);
const COLOR_NAMES = [["red", "green", "blue"], ["diffuse_red", "diffuse_green", "diffuse_blue"]];

interface PlyProperty {
  name: string;
  type: string;
  countType?: string;
}

interface PlyElement {
  name: string;
  count: number;
  properties: PlyProperty[];
}

/** Colors for one element type, as flat sRGB values from 0 to 1. */
interface ColorChannel {
  indices: number[];
  max: number;
  values: Float32Array;
  valid: boolean;
}

export interface PlyScan {
  /** Triangle fans for polygons with more than four sides, which PLYLoader drops. */
  fans: number[];
  vertexColors: Float32Array | null;
  /** One color per face, with the source face of each triangle in PLYLoader's order followed by `fans`. */
  faceColors: { values: Float32Array; triangleFaces: number[] } | null;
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
  return { format, elements, bodyStart: match[0].length + (head.startsWith("ply\r\n") ? 1 : 0) };
}

function colorChannel({ count, properties }: PlyElement): ColorChannel | null {
  const matches = COLOR_NAMES
    .map((names) => names.map((name) => properties.findIndex((property) => property.name === name)))
    .filter((indices) => indices.every((index) => index >= 0 && properties[index].countType === undefined));
  if (matches.length !== 1 || !count) return null;
  const types = new Set(matches[0].map((index) => PLY_TYPES[properties[index].type]));
  const max = COLOR_MAX.get([...types][0]);
  if (types.size !== 1 || max === undefined) return null;
  return { indices: matches[0], max, values: new Float32Array(count * 3), valid: true };
}

/** Bound and check the file before PLYLoader expands it, and collect colors whose encoding is unambiguous. */
export function scanPly(buffer: ArrayBuffer): PlyScan {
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
  const fanFaces: number[] = [];
  const loaderFaces: number[] = [];
  const colors: Record<string, ColorChannel | null> = {};
  let triangles = 0;
  for (const element of elements) {
    const { name, count, properties } = element;
    const isFaceElement = name === "face";
    const channel = isFaceElement || name === "vertex" ? colorChannel(element) : null;
    if (channel) colors[name] = channel;
    for (let i = 0; i < count; i++) {
      for (let p = 0; p < properties.length; p++) {
        const property = properties[p];
        if (property.countType === undefined) {
          const value = read(property.type);
          const component = channel ? channel.indices.indexOf(p) : -1;
          if (channel && component >= 0) {
            const color = value / channel.max;
            if (!(color >= 0 && color <= 1)) channel.valid = false;
            channel.values[i * 3 + component] = color;
          }
          continue;
        }
        const length = read(property.countType);
        if (!Number.isInteger(length) || length < 0) throw new Error("This PLY file has an invalid list.");
        const isFace = isFaceElement && ["vertex_indices", "vertex_index"].includes(property.name);
        if (isFace) triangles += Math.max(0, length - 2);
        if (triangles > MAX_TRIANGLES) throw new Error(TOO_COMPLEX);
        const polygon: number[] = [];
        for (let j = 0; j < length; j++) {
          const index = read(property.type);
          if (!isFace) continue;
          if (!Number.isInteger(index) || index < 0 || index >= vertices) throw new Error(INVALID);
          if (length > 4) polygon.push(index);
        }
        if (isFace) for (let j = 2; j < length; j++) (length > 4 ? fanFaces : loaderFaces).push(i);
        for (let j = 2; j < polygon.length; j++) fans.push(polygon[0], polygon[j - 1], polygon[j]);
      }
    }
  }
  if (!triangles) throw new Error(NO_FACES);
  const { vertex, face } = colors;
  return {
    fans,
    vertexColors: vertex?.valid ? vertex.values : null,
    faceColors: face?.valid ? { values: face.values, triangleFaces: loaderFaces.concat(fanFaces) } : null,
  };
}
