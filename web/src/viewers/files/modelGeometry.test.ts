import { describe, expect, it, vi } from "vitest";
import { registry } from "../../plugins";
import type { PreviewMeshData } from "../../types";
import { fitViewport, loadModel, MAX_PREVIEW_BYTES } from "./modelGeometry";

const noPreview = { meshPreview: vi.fn(async () => null) };

function load(kind: string, data: BlobPart, client: Parameters<typeof loadModel>[0] = noPreview) {
  return loadModel(client, "wing", { rev: "main", path: `model.${kind}`, file: { kind, data: new Blob([data]), rev: "main" } });
}

const SQUARE = "v 0 0 0\nv 200 0 0\nv 200 200 0\nv 0 200 0\n";

describe("OBJ preview", () => {
  it("combines groups, triangulates quads and keeps faces that share a group with lines", async () => {
    const { mesh, scale } = await load("obj", `mtllib https://example.com/a.mtl\no a\n${SQUARE}f 1 2 3 4\nl 1 2\no b\nusemtl red\nf -4 -3 -2 # last\n`);
    expect(scale).toBe(1);
    expect(mesh.preview_triangle_count).toBe(3);
    expect(mesh.indices).toEqual([0, 1, 2, 3, 4, 5, 6, 7, 8]);
    expect(mesh.normals).toHaveLength(mesh.positions.length);
    expect(mesh.normals[2]).toBeCloseTo(1);
    expect([mesh.bbox_min, mesh.bbox_max]).toEqual([[0, 0, 0], [200, 200, 0]]);
  });

  it("rejects missing vertices, non-finite coordinates and files without faces", async () => {
    await expect(load("obj", `${SQUARE}f 1 2 9\n`)).rejects.toThrow("invalid vertex references");
    await expect(load("obj", `${SQUARE}f 0 1 2\n`)).rejects.toThrow("invalid vertex references");
    await expect(load("obj", "v nan 0 0\nv 1 0 0\nv 0 1 0\nf 1 2 3\n")).rejects.toThrow("non-finite");
    await expect(load("obj", SQUARE)).rejects.toThrow("no polygon faces");
    await expect(load("obj", "")).rejects.toThrow("no polygon faces");
  });
});

const VERTEX = "property float x\nproperty float y\nproperty float z\n";
const FACE = "property list uchar int vertex_indices\n";

function asciiPly(faces: string[], faceProperties = FACE) {
  return `ply\nformat ascii 1.0\nelement vertex 5\n${VERTEX}element face ${faces.length}\n${faceProperties}end_header\n`
    + `0 0 0\n200 0 0\n300 100 0\n200 200 0\n0 200 0\n${faces.join("\n")}\n`;
}

function binaryPly(little: boolean) {
  const header = new TextEncoder().encode(
    `ply\nformat binary_${little ? "little" : "big"}_endian 1.0\nelement vertex 3\n${VERTEX}element face 1\n${FACE}end_header\n`,
  );
  const bytes = new Uint8Array(header.length + 36 + 13);
  bytes.set(header);
  const view = new DataView(bytes.buffer, header.length);
  [0, 0, 0, 200, 0, 0, 0, 200, 0].forEach((value, i) => view.setFloat32(i * 4, value, little));
  view.setUint8(36, 3);
  [0, 1, 2].forEach((value, i) => view.setInt32(37 + i * 4, value, little));
  return bytes;
}

describe("PLY preview", () => {
  it("triangulates quads and larger polygons", async () => {
    const { mesh } = await load("ply", asciiPly(["4 0 1 3 4", "5 0 1 2 3 4"]));
    expect(mesh.vertex_count).toBe(5);
    expect(mesh.preview_triangle_count).toBe(5);
    expect(mesh.indices.slice(6)).toEqual([0, 1, 2, 0, 2, 3, 0, 3, 4]);
    expect(mesh.normals).toHaveLength(mesh.positions.length);
    expect(mesh.normals[2]).toBeCloseTo(1);
  });

  it("keeps the correct corners when faces are colored", async () => {
    const { mesh } = await load("ply", asciiPly(["3 0 1 3 255 0 0"], `${FACE}property uchar red\nproperty uchar green\nproperty uchar blue\n`));
    expect(mesh.vertex_count).toBe(3);
    expect(Array.from(mesh.positions)).toEqual([0, 0, 0, 200, 0, 0, 200, 200, 0]);
  });

  const RGB = (type: string, names = ["red", "green", "blue"]) => names.map((name) => `property ${type} ${name}\n`).join("");
  const colored = (properties: string, colors: string[], faces = ["3 0 1 2"]) =>
    `ply\nformat ascii 1.0\nelement vertex 3\n${VERTEX}${properties}element face ${faces.length}\n${FACE}end_header\n`
      + `${["0 0 0", "200 0 0", "0 200 0"].map((point, i) => `${point} ${colors[i]}`).join("\n")}\n${faces.join("\n")}\n`;

  it.each([
    ["uchar", ["255 0 0", "0 255 0", "0 0 255"]],
    ["ushort", ["65535 0 0", "0 65535 0", "0 0 65535"]],
    ["float", ["1 0 0", "0 1 0", "0 0 1"]],
  ])("reads %s vertex colors as sRGB values from 0 to 1", async (type, colors) => {
    const { mesh } = await load("ply", colored(RGB(type), colors));
    expect(Array.from(mesh.vertex_colors!)).toEqual([1, 0, 0, 0, 1, 0, 0, 0, 1]);
    expect(mesh.vertex_count).toBe(3);
  });

  it("ignores colors with an ambiguous encoding", async () => {
    const plain = ["0 0 0", "9 9 9", "255 255 255"];
    for (const text of [
      colored(RGB("float"), plain), colored(RGB("int"), plain), colored(RGB("char"), ["0 0 0", "1 1 1", "2 2 2"]),
      colored(RGB("uchar", ["red", "green", "alpha"]), plain),
      colored("property uchar red\nproperty uchar green\nproperty float blue\n", plain),
      colored(RGB("uchar") + RGB("uchar", ["diffuse_red", "diffuse_green", "diffuse_blue"]), plain.map((color) => `${color} ${color}`)),
    ]) expect((await load("ply", text)).mesh.vertex_colors).toBeUndefined();
  });

  it("splits vertices so each face keeps its own color", async () => {
    const { mesh } = await load("ply", asciiPly(
      ["5 0 1 2 3 4 0 0 255", "4 0 1 3 4 255 0 0", "3 0 1 3 0 255 0"], `${FACE}${RGB("uchar")}`,
    ));
    expect(mesh.preview_triangle_count).toBe(6);
    expect(mesh.vertex_count).toBe(18);
    expect(mesh.normals).toHaveLength(mesh.positions.length);
    const triangleColors = Array.from({ length: 6 }, (_, i) => Array.from(mesh.vertex_colors!.slice(i * 9, i * 9 + 3)).join());
    expect(triangleColors).toEqual(["1,0,0", "1,0,0", "0,1,0", "0,0,1", "0,0,1", "0,0,1"]);
  });

  it.each([true, false])("reads binary files (little endian: %s)", async (little) => {
    const { mesh } = await load("ply", binaryPly(little));
    expect(mesh.positions).toEqual([0, 0, 0, 200, 0, 0, 0, 200, 0]);
    expect(mesh.indices).toEqual([0, 1, 2]);
  });

  it("rejects invalid, truncated, oversized and face-free files", async () => {
    await expect(load("ply", asciiPly(["3 0 1 5"]))).rejects.toThrow("invalid vertex references");
    await expect(load("ply", asciiPly(["3 0 1 -1"]))).rejects.toThrow("invalid vertex references");
    await expect(load("ply", asciiPly(["3 0 1 3"]).replace("300 100 0", "nan 100 0"))).rejects.toThrow("non-finite");
    await expect(load("ply", asciiPly([]))).rejects.toThrow("no polygon faces");
    await expect(load("ply", asciiPly(["3 0 1"]))).rejects.toThrow("truncated");
    await expect(load("ply", binaryPly(true).slice(0, -1))).rejects.toThrow("truncated");
    await expect(load("ply", asciiPly(["3 0 1 3"]).replace("face 1", "face 4000000000"))).rejects.toThrow("PLY header");
    await expect(load("ply", "solid wing")).rejects.toThrow("PLY header");
  });
});

describe("model loading", () => {
  const preview: PreviewMeshData = {
    positions: [0, 0, 0, 1, 0, 0, 0, 1, 0], normals: [], indices: [0, 1, 2], vertex_count: 3,
    preview_triangle_count: 1, original_triangle_count: 1, decimated: false, bbox_min: [0, 0, 0], bbox_max: [1, 1, 0],
  };

  it("uses only the server preview for UGRID", async () => {
    const meshPreview = vi.fn(async () => preview);
    const { mesh, scale } = await load("ugrid", "", { meshPreview });
    expect(meshPreview).toHaveBeenCalledWith("wing", "main", "model.ugrid");
    expect(scale).toBe(1000);
    expect(mesh.bbox_max).toEqual([1000, 1000, 0]);
    await expect(load("ugrid", "")).rejects.toThrow("unavailable");
    await expect(load("ugrid", "", { meshPreview: async () => ({ ...preview, indices: [0, 1, 3] }) })).rejects.toThrow("invalid vertex references");
  });

  it("does not read files over the preview limit", async () => {
    const data = { size: MAX_PREVIEW_BYTES + 1, text: vi.fn(), arrayBuffer: vi.fn() };
    for (const kind of ["obj", "ply"]) {
      const file = { kind, data: data as unknown as Blob, rev: "main" };
      await expect(loadModel(noPreview, "wing", { rev: "main", path: "a", file })).rejects.toThrow("preview limit");
    }
    expect(data.text).not.toHaveBeenCalled();
    expect(data.arrayBuffer).not.toHaveBeenCalled();
  });

  it("shrinks large models and rejects models without extent", () => {
    expect(fitViewport({ ...preview, bbox_max: [30_000, 0, 0] }).scale).toBeCloseTo(0.1);
    expect(() => fitViewport({ ...preview, bbox_max: [0, 0, 0] })).toThrow("no measurable extent");
  });

  it("routes model kinds to the mesh viewer with a download fallback", () => {
    const viewers = (kind: string) => registry
      .matchViewers({ type: "file", rev: "main", path: "model", file: { kind, data: new Blob(), rev: "main" } })
      .map(({ id }) => id);
    for (const kind of ["ply", "obj", "ugrid"]) expect(viewers(kind)).toEqual(["model", "binary"]);
    expect(viewers("stl")).toEqual(["stl", "binary"]);
    expect(viewers("binary")).toEqual(["binary"]);
  });
});
