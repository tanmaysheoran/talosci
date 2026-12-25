import { describe, expect, it } from "vitest";
import { Color, MeshBasicMaterial, MeshStandardMaterial } from "three";
import { boxGlbWithoutNormals, previewPng, texturedGlb } from "../../../e2e/engineeringFixtures";
import { boundedBody, decodeFormatScene, type FormatReport, type FormatScene } from "../../core/formatPreview";
import { parseGlb } from "./glbScene";
import { validateGlb } from "./glbValidation";
import { fieldColors, fieldRange, MISSING_COLOR } from "./sceneGeometry";

const snapshot = "a".repeat(64);
const contentHash = "b".repeat(64);
const report: FormatReport = {
  schema: "talos.inspection.v1", snapshot, path: "example.cdb", content_hash: contentHash, size_bytes: 256,
  format_id: "ansys/mapdl-cdb-archive", format_version: null, confidence: "confirmed", status: "ok",
  reader: null, units: { length: null }, candidates: [], warnings: [], metadata: {}, references: [],
};
const source: FormatScene = {
  schema: "talos.scene.v1", snapshot, path: report.path, content_hash: contentHash,
  format_id: report.format_id!, provenance: "fixture", units: null, warnings: [],
  objects: [{ id: "definition-1", name: "Body", first_triangle: 0, triangle_count: 2 }],
  geometry: {
    positions: [0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0],
    indices: [0, 1, 2, 0, 2, 3],
  },
  fields: [{ name: "Pressure", unit: "Pa", association: "face", values: [0, null] }],
};

describe("engineering scene payload", () => {
  it("validates identity and retains actual zero field samples", () => {
    expect(decodeFormatScene(source, report).fields?.[0].values).toEqual([0, null]);
    for (const change of [
      { snapshot: contentHash }, { content_hash: snapshot }, { glb_path: "../escape.glb" },
      { fields: [{ ...source.fields![0], values: [0] }] },
      { objects: [...source.objects, { id: "other-part", name: "Overlap", first_triangle: 1, triangle_count: 1 }] },
    ]) expect(() => decodeFormatScene({ ...source, ...change }, report)).toThrow();
  });

  it("limits even streamed responses without a length", async () => {
    const oversized = new Response(new Uint8Array(8));
    await expect(boundedBody(oversized, 7)).rejects.toThrow("download limit");
  });
});

describe("field colors", () => {
  const geometry = source.geometry!;
  const missing = new Color(MISSING_COLOR).toArray().map(Math.fround);

  it("keeps face values flat and does not paint a missing face as zero", () => {
    const field = source.fields![0];
    const range = fieldRange(field);
    expect(range).toEqual([0, 0]);
    const colors = fieldColors(geometry, field, range).array;
    expect(colors.slice(0, 3)).toEqual(colors.slice(3, 6));
    expect(Array.from(colors.slice(9, 12))).toEqual(missing);
    expect(Array.from(colors.slice(0, 3))).not.toEqual(missing);
  });

  it("keeps a missing vertex from interpolating into adjacent colors", () => {
    const field = { name: "Velocity", unit: "m/s", association: "vertex" as const, values: [0, 2, 4, null] };
    const colors = fieldColors(geometry, field, fieldRange(field)).array;
    expect(colors.slice(0, 3)).not.toEqual(colors.slice(3, 6));
    expect(Array.from(colors.slice(9))).toEqual([...missing, ...missing, ...missing]);
  });
});

describe("bounded GLB decoding", () => {
  const glb = (uri?: string) => texturedGlb(uri).buffer;

  it("accepts a two-triangle GLB with a validated internal texture", () => {
    expect(() => validateGlb(glb())).not.toThrow();
  });

  it("rejects a supplied blob URL or external texture before loading", () => {
    for (const uri of ["blob:https://talos.invalid/texture", "https://talos.invalid/texture.png"]) {
      expect(() => validateGlb(glb(uri))).toThrow("unsupported feature: uri");
    }
  });

  it("excludes only unlit source materials from tone mapping", async () => {
    for (const unlit of [true, false]) {
      const model = await parseGlb(boxGlbWithoutNormals([1, 1, 1], [192, 64, 32], unlit).buffer);
      const [{ object, source: material }] = model.parts;
      expect(object.geometry.hasAttribute("normal")).toBe(false);
      expect(material).toBeInstanceOf(unlit ? MeshBasicMaterial : MeshStandardMaterial);
      const { color, toneMapped } = material as MeshBasicMaterial | MeshStandardMaterial;
      expect(color.getHexString()).toBe("c04020");
      expect(toneMapped).toBe(!unlit);
      model.dispose();
    }
  });

  it("rejects GLB indices that leave the vertex buffer", () => {
    const bytes = glb();
    const data = new DataView(bytes);
    const binOffset = 28 + data.getUint32(12, true);
    data.setUint8(binOffset + 80 + previewPng().length, 255);
    expect(() => validateGlb(bytes)).toThrow("triangle index out of range");
  });
});
