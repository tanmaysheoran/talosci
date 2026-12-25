export const FORMAT_JSON_LIMIT = 16 * 1024 * 1024;
export const GLB_LIMIT = 32 * 1024 * 1024;
export const SNAPSHOT_ID = /^[0-9a-f]{64}$/;

export type Property = string | number | boolean | null;

export interface FormatReport {
  schema: "talos.inspection.v1";
  snapshot: string;
  path: string;
  content_hash: string | null;
  size_bytes: number;
  format_id: string | null;
  format_version: string | null;
  confidence: string;
  status: string;
  reader: { id: string; version: number; provider: string } | null;
  units: { length: string | null };
  candidates: string[];
  warnings: { code: string; message: string }[];
  metadata: Record<string, unknown>;
  references: { role: string; name: string; state: string; path: string | null }[];
}

export interface ScenePart {
  id: string;
  name: string;
  first_triangle: number;
  triangle_count: number;
  material?: string;
  properties?: Record<string, Property>;
}

export interface SceneField {
  name: string;
  association: "vertex" | "face";
  unit: string | null;
  frame?: string;
  component?: string;
  values: (number | null)[];
}

export interface SceneGeometry {
  positions: number[];
  indices: number[];
  vertex_colors?: number[];
}

export interface FormatScene {
  schema: "talos.scene.v1";
  snapshot: string;
  path: string;
  content_hash: string;
  format_id: string;
  provenance: string;
  units: string | null;
  up_axis?: "y" | "z";
  objects: ScenePart[];
  warnings: string[];
  geometry?: SceneGeometry;
  fields?: SceneField[];
  image_png?: string;
  glb_path?: string;
}

export function usesFormatPreview(path: string): boolean {
  return /\.(?:glb|blend\d*|ma|mb|f3[dz]|fcstd|sld(?:prt|asm|drw)|wbp[jz]|cdb|(?:cas|msh|dat)\.(?:h5|gz)|cas|dat|msh|p21)$/i.test(path);
}

export const isGlb = (path: string) => /\.glb$/i.test(path);

export async function boundedBody(response: Response, limit: number): Promise<ArrayBuffer> {
  const declared = Number(response.headers.get("Content-Length"));
  if (declared > limit) {
    await response.body?.cancel();
    throw new Error("The preview exceeds the download limit.");
  }
  if (!response.body) throw new Error("The server returned an empty preview.");
  const reader = response.body.getReader();
  const chunks: Uint8Array[] = [];
  let length = 0;
  try {
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      length += value.byteLength;
      if (length > limit) {
        await reader.cancel();
        throw new Error("The preview exceeds the download limit.");
      }
      chunks.push(value);
    }
  } finally {
    reader.releaseLock();
  }
  const bytes = new Uint8Array(length);
  let offset = 0;
  for (const chunk of chunks) {
    bytes.set(chunk, offset);
    offset += chunk.byteLength;
  }
  return bytes.buffer;
}

export async function previewJson(response: Response): Promise<unknown> {
  return JSON.parse(new TextDecoder("utf-8", { fatal: true }).decode(await boundedBody(response, FORMAT_JSON_LIMIT)));
}

export function record(value: unknown): value is Record<string, unknown> {
  return value !== null && typeof value === "object" && !Array.isArray(value);
}

export function integer(value: unknown, max: number): value is number {
  return typeof value === "number" && Number.isSafeInteger(value) && value >= 0 && value <= max;
}

function text(value: unknown): value is string {
  return typeof value === "string" && value.length <= 4096;
}

function nullableText(value: unknown): boolean {
  return value === null || text(value);
}

function finite(value: unknown): value is number {
  return typeof value === "number" && Number.isFinite(value);
}

function optionalText(value: unknown): boolean {
  return value === undefined || text(value);
}

function strings(value: unknown): boolean {
  return Array.isArray(value) && value.every(text);
}

function matchingSnapshot(snapshot: unknown, rev: string): snapshot is string {
  return typeof snapshot === "string" && SNAPSHOT_ID.test(snapshot) && (!SNAPSHOT_ID.test(rev) || snapshot === rev);
}

export function decodeFormatReport(value: unknown, rev: string, path: string): FormatReport {
  if (!record(value) || value.schema !== "talos.inspection.v1" || value.path !== path
    || !matchingSnapshot(value.snapshot, rev) || !nullableText(value.content_hash)
    || !integer(value.size_bytes, Number.MAX_SAFE_INTEGER) || !nullableText(value.format_id)
    || !nullableText(value.format_version) || !text(value.status) || !text(value.confidence)
    || !strings(value.candidates) || !record(value.metadata) || !record(value.units) || !nullableText(value.units.length)
    || (value.reader !== null && (!record(value.reader) || !text(value.reader.id)
      || !integer(value.reader.version, Number.MAX_SAFE_INTEGER) || !text(value.reader.provider)))
    || !Array.isArray(value.warnings) || !value.warnings.every((item) => record(item) && text(item.code) && text(item.message))
    || !Array.isArray(value.references) || !value.references.every((item) =>
      record(item) && text(item.role) && text(item.state) && text(item.name) && nullableText(item.path))) {
    throw new Error("The server returned an invalid inspection report.");
  }
  return value as unknown as FormatReport;
}

function sceneGeometry(value: unknown): SceneGeometry {
  if (!record(value) || !Array.isArray(value.positions) || !Array.isArray(value.indices)) {
    throw new Error("The server returned invalid scene geometry.");
  }
  const { positions, indices, vertex_colors: colors } = value;
  const vertices = positions.length / 3;
  if (!integer(vertices, 600_000) || vertices < 3 || !integer(indices.length / 3, 200_000) || !indices.length
    || !positions.every((n) => finite(n) && Number.isFinite(Math.fround(n)))
    || !indices.every((n) => integer(n, vertices - 1))
    || (colors !== undefined && (!Array.isArray(colors) || colors.length !== positions.length
      || !colors.every((n) => finite(n) && n >= 0 && n <= 1)))) {
    throw new Error("The scene geometry is invalid or exceeds the preview budget.");
  }
  return { positions, indices, vertex_colors: colors as number[] | undefined };
}

function sceneParts(value: unknown, triangles: number): value is ScenePart[] {
  if (!Array.isArray(value) || value.length > 20_000) return false;
  const ids = new Set<string>();
  const ranges: [number, number][] = [];
  for (const item of value) {
    if (!record(item) || !text(item.id) || !item.id || ids.has(item.id) || !text(item.name) || !optionalText(item.material)
      || !integer(item.first_triangle, triangles) || !integer(item.triangle_count, triangles - item.first_triangle)
      || (item.properties !== undefined && (!record(item.properties) || Object.entries(item.properties).some(
        ([key, prop]) => !text(key) || !(nullableText(prop) || typeof prop === "boolean" || finite(prop)),
      )))) return false;
    ids.add(item.id);
    if (item.triangle_count) ranges.push([item.first_triangle, item.first_triangle + item.triangle_count]);
  }
  return ranges.sort(([left], [right]) => left - right).every(([start], index) => index === 0 || start >= ranges[index - 1][1]);
}

function sceneFields(value: unknown, geometry: SceneGeometry | undefined): boolean {
  return Array.isArray(value) && value.length <= 256 && value.every((field) => record(field)
    && text(field.name) && nullableText(field.unit) && optionalText(field.frame) && optionalText(field.component)
    && (field.association === "vertex" || field.association === "face") && Array.isArray(field.values) && geometry
    && field.values.length === (field.association === "vertex" ? geometry.positions.length : geometry.indices.length) / 3
    && field.values.every((sample) => sample === null || finite(sample)));
}

function companionPath(value: unknown): boolean {
  return text(value) && isGlb(value) && !/[:\\\x00-\x1f]/.test(value)
    && value.split("/").every((segment) => segment !== "" && segment !== "." && segment !== ".." && segment.toLowerCase() !== ".talos");
}

export function decodeFormatScene(value: unknown, report: FormatReport): FormatScene {
  if (!record(value) || value.schema !== "talos.scene.v1" || value.path !== report.path || value.snapshot !== report.snapshot
    || !text(value.content_hash) || (report.content_hash && value.content_hash !== report.content_hash)
    || !text(value.format_id) || (report.format_id && value.format_id !== report.format_id)
    || !text(value.provenance) || !nullableText(value.units) || !strings(value.warnings)
    || (value.up_axis !== undefined && value.up_axis !== "y" && value.up_axis !== "z")
    || (!value.geometry && !value.image_png && !value.glb_path)
    || (value.image_png !== undefined && (typeof value.image_png !== "string" || value.image_png.length > FORMAT_JSON_LIMIT))
    || (value.glb_path !== undefined && !companionPath(value.glb_path))) {
    throw new Error("The server returned an invalid engineering scene or changed snapshots.");
  }
  const geometry = value.geometry === undefined ? undefined : sceneGeometry(value.geometry);
  if (!sceneParts(value.objects, (geometry?.indices.length ?? 0) / 3)
    || (value.fields !== undefined && !sceneFields(value.fields, geometry))) {
    throw new Error("The scene contains invalid objects or field samples.");
  }
  return { ...value, geometry } as unknown as FormatScene;
}
