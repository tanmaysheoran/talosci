import { afterEach, describe, expect, it, vi } from "vitest";
import type { PreviewMeshData, StaticDemoBundle } from "../types";
import { HttpApiClient, StaticBundleClient } from "./api";
import { decodeBinaryPreview } from "./binaryPreview";
import { encodePreview, sheetMesh } from "./previewFixture";
import { previewSource } from "./previewSource";
import {
  describePreview, deviceTriangleBudget, originalUnavailable, PreviewLimitError, refinePreview,
  type LoadedPreview, type PreviewDetail, type PreviewRequest, type PreviewSource,
} from "./previewTiers";

describe("binary preview payload", () => {
  it("reads arrays, metadata and colors for every padding length", () => {
    for (const pad of ["", "x", "xx", "xxx"]) {
      const source = sheetMesh(2, 9, [1, 0.5, 0]);
      const mesh = decodeBinaryPreview(encodePreview(source, { pad }));
      expect(Array.from(mesh.positions)).toEqual(source.positions);
      expect(Array.from(mesh.normals)).toEqual(source.normals);
      expect(Array.from(mesh.indices)).toEqual(source.indices);
      expect(Array.from(mesh.vertex_colors!)).toEqual(source.vertex_colors);
      expect(mesh).toMatchObject({ preview_triangle_count: 2, original_triangle_count: 9, vertex_count: 6, decimated: true });
    }
    expect(decodeBinaryPreview(encodePreview(sheetMesh(1))).vertex_colors).toBeUndefined();
  });

  it("accepts unversioned previews from the original binary endpoint", () => {
    const legacy = encodePreview(sheetMesh(1), { schema: undefined });
    expect(decodeBinaryPreview(legacy).preview_triangle_count).toBe(1);
  });

  it("rejects missing, extra and inconsistent bytes", () => {
    const valid = encodePreview(sheetMesh(2));
    const extra = new Uint8Array(valid.byteLength + 4);
    extra.set(new Uint8Array(valid));
    for (const buffer of [new ArrayBuffer(0), valid.slice(0, 3), valid.slice(0, 40), valid.slice(0, -4), valid.slice(0, -1), extra.buffer]) {
      expect(() => decodeBinaryPreview(buffer)).toThrow("invalid mesh preview");
    }
    const oversized = valid.slice(0);
    new DataView(oversized).setUint32(0, 0xffff_ffff, true);
    expect(() => decodeBinaryPreview(oversized)).toThrow("metadata length");
    const padded = [0, 1, 2, 3].map((length) => encodePreview(sheetMesh(1), { pad: "x".repeat(length) }))
      .find((buffer) => new DataView(buffer).getUint32(0, true) % 4 !== 0)!;
    new Uint8Array(padded)[4 + new DataView(padded).getUint32(0, true)] = 1;
    expect(() => decodeBinaryPreview(padded)).toThrow("padding");
  });

  it.each<[string, unknown]>([
    ["schema", "talos.mesh-preview.v2"], ["schema", null], ["bbox_min", [401, 0, 0]],
    ["vertex_count", -1], ["vertex_count", 1.5], ["vertex_count", 6_000_001], ["vertex_count", "6"],
    ["preview_triangle_count", 2_000_001], ["original_triangle_count", 1], ["decimated", 0],
    ["has_vertex_colors", undefined], ["bbox_min", [0, 0]], ["bbox_max", [0, null, 0]],
  ])("rejects metadata with %s = %s", (name, value) => {
    expect(() => decodeBinaryPreview(encodePreview(sheetMesh(2), { [name]: value }))).toThrow("invalid mesh preview");
  });

  it("rejects unsafe geometry values", () => {
    const broken = (change: Partial<PreviewMeshData>) => () =>
      decodeBinaryPreview(encodePreview({ ...sheetMesh(1, 1, [0, 0, 0]), ...change }));
    expect(broken({ positions: [0, 0, NaN, 1, 0, 0, 0, 1, 0] })).toThrow("positions");
    expect(broken({ normals: [0, 0, Infinity, 0, 0, 1, 0, 0, 1] })).toThrow("normals");
    expect(broken({ indices: [0, 1, 3] })).toThrow("index out of range");
    expect(broken({ vertex_colors: [0, 0, 1.1, 0, 0, 0, 0, 0, 0] })).toThrow("color");
    expect(broken({ vertex_colors: [0, 0, NaN, 0, 0, 0, 0, 0, 0] })).toThrow("color");
  });
});

describe("preview clients", () => {
  afterEach(() => vi.unstubAllGlobals());
  const client = new HttpApiClient(new URL("http://talos.test/"));
  const request = { maxTriangles: 250_000, original: false };

  function respond(response: Response) {
    const fetch = vi.fn(async (_url: URL, _init?: RequestInit) => response);
    vi.stubGlobal("fetch", fetch);
    return fetch;
  }

  it("requests binary data and passes the abort signal", async () => {
    const fetch = respond(new Response(encodePreview(sheetMesh(2)), { headers: { "Content-Type": "application/octet-stream" } }));
    const { signal } = new AbortController();
    const load = await client.meshPreviewDetail("wing", "main", "a b.step", {
      maxTriangles: 2_000_000, original: true, extra: { quality: "fine", part: "p1" }, signal,
    });
    expect(load).toMatchObject({ limit: 2_000_000, mesh: { preview_triangle_count: 2 } });
    const [url, init] = fetch.mock.calls[0];
    expect(url.pathname).toBe("/api/repos/wing/mesh/preview");
    expect(Object.fromEntries(url.searchParams)).toEqual({
      rev: "main", path: "a b.step", format: "binary", max_triangles: "2000000", original: "true", quality: "fine", part: "p1",
    });
    expect(init?.signal).toBe(signal);
  });

  it("accepts JSON from an older server and stays within its limit", async () => {
    const fetch = respond(Response.json(sheetMesh(2, 900)));
    expect(await client.meshPreviewDetail("wing", "main", "a.stl", request)).toMatchObject({ limit: 200_000 });
    expect(fetch.mock.calls[0][0].searchParams.has("original")).toBe(false);
  });

  it("pins refinements and a retry after a branch moves", async () => {
    const snapshot = "c".repeat(64);
    let moved = false;
    const fetch = vi.fn(async (url: URL) => {
      const rev = url.searchParams.get("rev");
      if (url.searchParams.get("max_triangles") === "50000") {
        expect(rev).toBe("main");
        return Response.json(sheetMesh(2, 900_000), { headers: { "X-Talos-Snapshot": snapshot } });
      }
      expect(rev).toBe(snapshot);
      if (!moved) return Response.json({ detail: "Preview worker is busy." }, { status: 503 });
      return Response.json(sheetMesh(3, 900_000));
    });
    vi.stubGlobal("fetch", fetch);
    let prior: (LoadedPreview | null)[] | undefined;
    const options = {
      source: previewSource(client, "wing", "k", [{ rev: "main", path: "a.stl" }]),
      detail: "standard" as const, budget: 2_000_000, signal: new AbortController().signal,
      onProgress: (loads: (LoadedPreview | null)[]) => { prior = loads; },
    };
    await expect(refinePreview(options)).rejects.toThrow("Preview worker is busy.");
    moved = true;
    await refinePreview({ ...options, prior });
    expect(prior?.[0]).toMatchObject({ snapshot, mesh: { preview_triangle_count: 3 } });
    expect(fetch).toHaveBeenCalledTimes(3);
  });

  it("rejects a preview from a different snapshot when the requested revision is immutable", async () => {
    for (const header of ["b".repeat(64), "main", ""]) {
      respond(Response.json(sheetMesh(1), { headers: { "X-Talos-Snapshot": header } }));
      await expect(client.meshPreviewDetail("wing", "a".repeat(64), "a.stl", request))
        .rejects.toThrow("does not match the requested snapshot");
    }
  });

  it("distinguishes missing previews from failures and unknown payloads", async () => {
    respond(Response.json({ detail: "gone" }, { status: 404 }));
    expect(await client.meshPreviewDetail("wing", "main", "a.stl", request)).toBeNull();
    respond(Response.json({ detail: "too many triangles" }, { status: 422 }));
    await expect(client.meshPreviewDetail("wing", "main", "a.stl", request)).rejects.toThrow("too many triangles");
    respond(Response.json({ detail: "cannot be reduced" }, { status: 413 }));
    await expect(client.meshPreviewDetail("wing", "main", "a.stl", request)).rejects.toThrow(PreviewLimitError);
    respond(new Response("<html>", { headers: { "Content-Type": "text/html" } }));
    await expect(client.meshPreviewDetail("wing", "main", "a.stl", request)).rejects.toThrow("unsupported mesh preview");
  });

  it("keeps static bundles and browser-parsed files at a single level of detail", async () => {
    const bundle = {
      default_base: "a", default_head: "b", meshes: { "a.stl": { base: sheetMesh(1), head: sheetMesh(2, 90) } },
    } as unknown as StaticDemoBundle;
    const { signal } = new AbortController();
    const source = previewSource(new StaticBundleClient(bundle, new URL("http://talos.test/")), "demo", "k", [
      { rev: "a", path: "a.stl", side: "base" }, { rev: "b", path: "a.stl", side: "head" },
      { rev: "b", path: "missing.stl" }, { rev: "b", path: "missing.stl", fallback: async () => sheetMesh(3) },
    ]);
    const loads = await Promise.all([0, 1, 2, 3].map((index) => source.load(index, request, signal)));
    expect(loads.map((load) => load && [load.mesh.preview_triangle_count, load.limit])).toEqual([[1, 0], [2, 0], null, [3, 0]]);
  });
});

function fakeSource(originals: (number | null)[], limit = 2_000_000) {
  const requests: [number, PreviewRequest][] = [];
  const source: PreviewSource = {
    key: "model",
    count: originals.length,
    load: async (index, request) => {
      requests.push([index, request]);
      const original = originals[index];
      if (original === null) return null;
      const shown = request.original ? original : Math.min(original, request.maxTriangles);
      return {
        limit,
        mesh: { ...sheetMesh(1), preview_triangle_count: shown, original_triangle_count: original, decimated: shown < original },
      };
    },
  };
  return { source, requests };
}

async function refine(
  source: PreviewSource, detail: PreviewDetail, { budget = 2_000_000, prior }: { budget?: number; prior?: (LoadedPreview | null)[] } = {},
) {
  const updates: (LoadedPreview | null)[][] = [];
  await refinePreview({
    source, detail, budget, prior, signal: new AbortController().signal, onProgress: (loads) => updates.push(loads),
  });
  return { updates, last: updates.at(-1) ?? prior! };
}

const sizes = (requests: [number, PreviewRequest][]) =>
  requests.map(([, { maxTriangles, original }]) => (original ? "original" : maxTriangles));

describe("progressive refinement", () => {
  it.each<[PreviewDetail, (number | string)[]]>([
    ["auto", [50_000, 250_000, 1_000_000, "original"]],
    ["standard", [50_000, 250_000]],
    ["high", [50_000, 1_000_000]],
    ["original", [50_000, "original"]],
  ])("loads the tiers for %s", async (detail, expected) => {
    const { source, requests } = fakeSource([1_500_000]);
    const { updates } = await refine(source, detail);
    expect(sizes(requests)).toEqual(expected);
    expect(updates).toHaveLength(expected.length);
  });

  it("stops once the original is shown", async () => {
    const { source, requests } = fakeSource([120_000]);
    const { last } = await refine(source, "auto");
    expect(sizes(requests)).toEqual([50_000, 250_000]);
    expect(describePreview(last[0]!.mesh)).toBe(`Original · ${(120_000).toLocaleString()} triangles`);
  });

  it("never requests an original over the limit, and says it is unavailable", async () => {
    const auto = fakeSource([3_000_000]);
    const { last } = await refine(auto.source, "auto");
    expect(sizes(auto.requests)).toEqual([50_000, 250_000, 1_000_000]);
    expect(originalUnavailable(last, 2_000_000)).toBe(true);
    expect(describePreview(last[0]!.mesh)).toMatch(/^Preview · .* of .* triangles$/);

    const explicit = fakeSource([3_000_000]);
    await refine(explicit.source, "original");
    expect(sizes(explicit.requests)).toEqual([50_000, 2_000_000]);
  });

  it("respects older servers and small devices", async () => {
    const legacy = fakeSource([1_500_000], 200_000);
    await refine(legacy.source, "auto");
    expect(sizes(legacy.requests)).toEqual([50_000, 200_000]);

    const small = fakeSource([1_500_000]);
    await refine(small.source, "auto", { budget: 250_000 });
    expect(sizes(small.requests)).toEqual([50_000, 250_000]);

    expect(deviceTriangleBudget({ deviceMemory: 2 })).toBe(250_000);
    expect(deviceTriangleBudget({ deviceMemory: 4 })).toBe(1_000_000);
    expect(deviceTriangleBudget({ deviceMemory: 8 })).toBe(2_000_000);
    expect(deviceTriangleBudget({ maxTouchPoints: 5 })).toBe(1_000_000);
  });

  it("shares the budget between both sides and leaves absent or finished sides alone", async () => {
    const pair = fakeSource([1_500_000, 80_000]);
    const { last } = await refine(pair.source, "auto");
    expect(pair.requests.filter(([index]) => index === 0).map(([, request]) => request.maxTriangles)).toEqual([50_000, 250_000, 1_000_000]);
    expect(pair.requests.filter(([index]) => index === 1)).toHaveLength(2);
    expect(originalUnavailable(last, 2_000_000)).toBe(true);

    const added = fakeSource([null, 80_000]);
    expect((await refine(added.source, "auto")).last[0]).toBeNull();
    expect(added.requests.filter(([index]) => index === 0)).toHaveLength(1);
  });

  it("continues from the displayed mesh when the detail changes", async () => {
    const { source, requests } = fakeSource([1_500_000]);
    const { last: standard } = await refine(source, "standard");
    requests.length = 0;
    const { last: complete } = await refine(source, "auto", { prior: standard });
    expect(sizes(requests)).toEqual([1_000_000, "original"]);
    requests.length = 0;
    await refine(source, "auto", { prior: complete });
    expect(requests).toEqual([]);
    const { last: reduced } = await refine(source, "standard", { prior: complete });
    expect(sizes(requests)).toEqual([250_000]);
    expect(reduced[0]!.mesh.decimated).toBe(true);
  });

  it("starts at a higher tier when the server cannot reduce the mesh further", async () => {
    const { source, requests } = fakeSource([1_500_000]);
    const load: PreviewSource["load"] = async (index, request, signal) => {
      const result = await source.load(index, request, signal);
      if (request.maxTriangles < 1_000_000) throw new PreviewLimitError("could not be reduced");
      return result;
    };
    const { updates } = await refine({ ...source, load }, "auto");
    expect(sizes(requests)).toEqual([50_000, 250_000, 1_000_000, "original"]);
    expect(updates).toHaveLength(2);

    const refused = fakeSource([3_000_000]);
    const refuse: PreviewSource["load"] = async (index, request, signal) => {
      await refused.source.load(index, request, signal);
      throw new PreviewLimitError("could not be reduced");
    };
    await expect(refine({ ...refused.source, load: refuse }, "auto")).rejects.toThrow("could not be reduced");
    expect(sizes(refused.requests)).toEqual([50_000, 250_000, 1_000_000, 2_000_000]);
  });

  it("settles when some source triangles can never be displayed", async () => {
    const partial = (original: number) => {
      const { source, requests } = fakeSource([original]);
      const load: PreviewSource["load"] = async (index, request, signal) => {
        const result = await source.load(index, request, signal);
        if (request.original) throw new PreviewLimitError("cannot be displayed exactly");
        const preview_triangle_count = Math.min(result!.mesh.preview_triangle_count, original - 1);
        return { ...result!, mesh: { ...result!.mesh, preview_triangle_count, decimated: true } };
      };
      return { source: { ...source, load }, requests };
    };
    const small = partial(120_000);
    const { last } = await refine(small.source, "auto");
    expect(sizes(small.requests)).toEqual([50_000, 250_000]);
    expect(describePreview(last[0]!.mesh)).toMatch(/^Preview/);
    await expect(refine(small.source, "original", { prior: last })).rejects.toThrow("cannot be displayed exactly");

    const large = partial(1_500_000);
    expect((await refine(large.source, "auto")).last[0]!.mesh.preview_triangle_count).toBe(1_000_000);
    expect(sizes(large.requests)).toEqual([50_000, 250_000, 1_000_000, "original"]);
  });

  it("ignores results that arrive after an abort", async () => {
    const controller = new AbortController();
    const onProgress = vi.fn();
    const { source } = fakeSource([1_500_000]);
    const run = refinePreview({
      source: { ...source, load: async (...args) => { controller.abort(); return source.load(...args); } },
      detail: "auto", budget: 2_000_000, signal: controller.signal, onProgress,
    });
    await expect(run).rejects.toMatchObject({ name: "AbortError" });
    expect(onProgress).not.toHaveBeenCalled();
  });

  it("reports a failed refinement after showing the first mesh", async () => {
    const { source } = fakeSource([1_500_000]);
    const onProgress = vi.fn();
    const load: PreviewSource["load"] = async (index, request, signal) =>
      request.maxTriangles > 50_000 ? null : source.load(index, request, signal);
    await expect(refinePreview({
      source: { ...source, load }, detail: "auto", budget: 2_000_000, signal: new AbortController().signal, onProgress,
    })).rejects.toThrow("level of detail is unavailable");
    expect(onProgress).toHaveBeenCalledTimes(1);
  });
});
