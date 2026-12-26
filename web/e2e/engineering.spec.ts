import { createHash } from "node:crypto";
import { expect, test, type Locator, type Page } from "@playwright/test";
import type { FormatReport, FormatScene } from "../src/core/formatPreview";
import { boxGlbWithoutNormals, boxMesh, previewPng, texturedGlb, type Triple } from "./engineeringFixtures";
import { mockRepoRoutes } from "./reviewFixtures";

test.setTimeout(75_000);
test.use({ hasTouch: true, launchOptions: { args: ["--enable-unsafe-swiftshader"] } });

const PIN = "c".repeat(64);
const HASH = createHash("sha256").update("fixture source").digest("hex");
const WIDTH = 2;
const HEIGHT = 2;

function report(path: string, format: string | null, original?: Uint8Array): FormatReport {
  const hash = original ? createHash("sha256").update(original).digest("hex") : HASH;
  return {
    schema: "talos.inspection.v1", snapshot: PIN, path, content_hash: hash, size_bytes: original?.length ?? 14,
    format_id: format, format_version: format ? "1" : null, confidence: format ? "confirmed" : "unknown",
    status: format ? "ok" : "unavailable", reader: null, units: { length: "mm" },
    candidates: [], warnings: [], metadata: { source: "fixture source" }, references: [],
  };
}

function scene(path: string, format_id: string, change: Partial<FormatScene>): FormatScene {
  return {
    schema: "talos.scene.v1", snapshot: PIN, content_hash: HASH, path, format_id,
    provenance: "snapshot source", units: "mm", objects: [], warnings: [], ...change,
  };
}

async function serveEngineering(page: Page, descriptor: FormatReport, payload?: FormatScene, glb?: Uint8Array) {
  const calls: [string, string | null, string | null][] = [];
  await mockRepoRoutes(page, {
    handleOperation: async (route, url, operation) => {
      if (operation === "formats/inspect" || operation === "formats/scene" || operation === "file") {
        const [rev, path] = ["rev", "path"].map((key) => url.searchParams.get(key));
        const previous = calls.at(-1);
        if (previous?.[0] !== operation || previous[1] !== rev || previous[2] !== path) calls.push([operation, rev, path]);
        if (operation !== "formats/inspect" && rev !== PIN) {
          await route.fulfill({ status: 409, json: { detail: "The branch moved after inspection." } });
          return true;
        }
      }
      if (operation === "formats/inspect") {
        await route.fulfill({ json: descriptor });
        return true;
      }
      if (operation === "formats/scene") {
        await route.fulfill(payload
          ? { json: payload }
          : { status: 422, json: { detail: "No scene reader is available for this file." } });
        return true;
      }
      if (operation === "file" && glb) {
        await route.fulfill({
          body: Buffer.from(glb),
          contentType: "application/octet-stream",
          headers: { "X-Talos-Revision": PIN, "X-Talos-Kind": "binary" },
        });
        return true;
      }
      return false;
    },
  });
  await page.goto(`/wing/blob/main/${descriptor.path}`);
  return calls;
}

async function surfacePixels(canvas: Locator, color: "red" | "blue" | Triple) {
  const screenshot = (await canvas.screenshot()).toString("base64");
  return canvas.evaluate(async (_element, { screenshot, color }) => {
    const raw = Uint8Array.from(atob(screenshot), (character) => character.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([raw], { type: "image/png" }));
    const stage = new OffscreenCanvas(bitmap.width, bitmap.height);
    const context = stage.getContext("2d")!;
    context.drawImage(bitmap, 0, 0);
    const pixels = context.getImageData(0, 0, stage.width, stage.height).data;
    bitmap.close();
    let count = 0;
    let [left, right, top, bottom] = [Infinity, -Infinity, Infinity, -Infinity];
    for (let at = 0; at < pixels.length; at += 4) {
      const [red, green, blue] = [pixels[at], pixels[at + 1], pixels[at + 2]];
      const matches = color === "red" ? red > 90 && red > green + 35 && red > blue + 35
        : color === "blue" ? blue > 90 && blue > red + 35
        : [red, green, blue].every((value, channel) => Math.abs(value - color[channel]) <= 4);
      if (!matches) continue;
      count++;
      const x = at / 4 % stage.width;
      const y = Math.floor(at / 4 / stage.width);
      [left, right, top, bottom] = [Math.min(left, x), Math.max(right, x), Math.min(top, y), Math.max(bottom, y)];
    }
    const sample = (x: number, y: number) => {
      const at = 4 * (Math.floor(y) * stage.width + Math.floor(x));
      return Array.from(pixels.slice(at, at + 3));
    };
    return {
      count,
      width: count ? right - left + 1 : 0,
      height: count ? bottom - top + 1 : 0,
      center: sample(stage.width / 2, stage.height / 2),
      background: sample(4, stage.height - 5),
    };
  }, { screenshot, color });
}

const partRow = (page: Page, name: string) =>
  page.getByRole("grid", { name: "Parts" }).locator("tr[data-row-id]").filter({ hasText: name });

async function paintedPixels(canvas: Locator, color: "red" | "blue"): Promise<number> {
  return (await surfacePixels(canvas, color)).count;
}

function colorDistance(first: number[], second: number[]): number {
  return Math.max(...first.map((value, channel) => Math.abs(value - second[channel])));
}

test("selects original materials and displays face and vertex fields from one pinned scene", async ({ page }) => {
  const path = "results/pressure.dat.h5";
  const format = "ansys/fluent-data-hdf5";
  const calls = await serveEngineering(page, report(path, format), scene(path, format, {
    geometry: {
      positions: [-2, -1, 0, 0, -1, 0, -2, 1, 0, 0, -1, 0, 2, -1, 0, 2, 1, 0],
      indices: [0, 1, 2, 3, 4, 5],
      vertex_colors: [1, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 1],
    },
    objects: [
      { id: "zone-12", name: "Inlet", first_triangle: 0, triangle_count: 1, material: "Alloy 6061", properties: { "Zone ID": 12 } },
      { id: "zone-34", name: "Outlet", first_triangle: 1, triangle_count: 1, properties: { "Zone ID": 34 } },
    ],
    fields: [
      { name: "Pressure", unit: "Pa", association: "face", values: [101325, null], frame: "step-17" },
      { name: "Pressure", unit: "Pa", association: "face", values: [101400, 101390], frame: "step-18" },
      { name: "Velocity", unit: "m/s", association: "vertex", values: [2, 4, 6, 8, null, 10], component: "x" },
    ],
  }));
  await expect(page.getByRole("button", { name: "Fit all" })).toBeVisible({ timeout: 25_000 });
  const canvas = page.locator(".engineering-canvas canvas");
  await expect.poll(() => paintedPixels(canvas, "red"), { timeout: 15_000 }).toBeGreaterThan(200);

  await partRow(page, "Inlet").click();
  await expect(page.getByLabel("Selected part properties")).toContainText("Alloy 6061");
  await expect(page.getByLabel("Selected part properties")).toContainText("zone-12");
  const display = page.getByRole("combobox", { name: "Surface display" });
  await display.selectOption({ label: "Pressure · step-17 · face · Pa" });
  const legend = page.getByRole("region", { name: "Field legend" });
  await expect(legend).toContainText("Pressure · step-17 · face · Pa");
  await expect(legend).toContainText("Triangle 1 · 101,325 Pa");
  await expect.poll(() => paintedPixels(canvas, "red"), { timeout: 15_000 }).toBe(0);
  await partRow(page, "Outlet").click();
  await expect(legend).toContainText("Triangle 2 · No data");
  await display.selectOption({ label: "Pressure · step-18 · face · Pa" });
  await expect(legend).toContainText("Triangle 2 · 101,390 Pa");
  await expect.poll(() => paintedPixels(canvas, "blue"), { timeout: 15_000 }).toBeGreaterThan(50);
  await display.selectOption({ label: "Velocity · x · vertex · m/s" });
  await expect(legend).toContainText("Velocity · x · vertex · m/s");
  await expect(legend).toContainText("Triangle 2 · 8 / No data / 10 m/s");
  await display.selectOption("neutral");
  await expect(legend).toHaveCount(0);
  expect(await paintedPixels(canvas, "red")).toBe(0);
  await display.selectOption("original");
  await expect.poll(() => paintedPixels(canvas, "red")).toBeGreaterThan(200);
  await page.getByText("File inspection", { exact: true }).click();
  await expect(page.getByText('"source": "fixture source"', { exact: false })).toBeVisible();
  await expect(page.getByRole("link", { name: "Download snapshot file" })).toHaveAttribute("href", new RegExp(`rev=${PIN}`));
  expect(calls).toEqual([["formats/inspect", "main", path], ["formats/scene", PIN, path]]);

  for (const width of [1280, 360]) {
    await page.setViewportSize({ width, height: 780 });
    const [used, available] = await display.evaluate((node) => [node, node.closest("label")!]
      .map((element) => element.getBoundingClientRect().width));
    expect(used).toBeCloseTo(available, 0);
    expect((await partRow(page, "Outlet").boundingBox())!.height).toBe(28);
  }

  await display.selectOption({ label: "Pressure · step-18 · face · Pa" });
  await display.scrollIntoViewIfNeeded();
  await expect(display).toBeInViewport();
  await expect(legend).toContainText("Triangle 2 · 101,390 Pa");
  await expect(canvas).toHaveCSS("touch-action", "pan-y");
  expect(await page.locator(".engineering-file-view").evaluate((node) => node.scrollWidth)).toBeLessThanOrEqual(360);
});

for (const companion of [false, true]) {
  test(`renders embedded PBR textures from a ${companion ? "snapshot companion" : "direct GLB"}`, async ({ page }) => {
    const glb = texturedGlb();
    const glbPath = "models/preview.glb";
    const path = companion ? "models/plate.sldprt" : glbPath;
    const format = companion ? "native/solidworks-part" : null;
    const calls = await serveEngineering(page, report(path, format, companion ? undefined : glb), companion
      ? scene(path, format!, { glb_path: glbPath, units: "m", provenance: "snapshot-bound-glb" }) : undefined, glb);
    await expect(page.getByRole("button", { name: "Fit all" })).toBeVisible({ timeout: 30_000 });
    await partRow(page, "Textured plate").click();
    const properties = page.getByLabel("Selected part properties");
    await expect(properties).toContainText("Painted composite");
    await expect(properties).toContainText("Roughness");
    await expect(properties).toContainText("Base color texture");
    await expect(properties).toContainText(`${WIDTH} × ${HEIGHT}`);
    const canvas = page.locator(".engineering-canvas canvas");
    await expect.poll(() => paintedPixels(canvas, "red")).toBeGreaterThan(50);
    await expect.poll(() => paintedPixels(canvas, "blue")).toBeGreaterThan(50);
    await page.getByLabel("Surface display").selectOption("neutral");
    expect(await paintedPixels(canvas, "red")).toBe(0);
    expect(calls).toEqual([
      ["formats/inspect", "main", path],
      ...(companion ? [["formats/scene", PIN, path]] : []),
      ["file", PIN, glbPath],
    ]);
  });
}

test("keeps exact unlit colors and lights the neutral surface of a GLB without normals", async ({ page }) => {
  const authored: Triple = [192, 64, 32];
  const glb = boxGlbWithoutNormals([1, 1, 1], authored);
  const path = "models/unlit.glb";
  await serveEngineering(page, report(path, null, glb), undefined, glb);
  await expect(page.getByRole("button", { name: "Fit all" })).toBeVisible({ timeout: 30_000 });
  const canvas = page.locator(".engineering-canvas canvas");
  const display = page.getByLabel("Surface display");
  const originalError = async () => colorDistance((await surfacePixels(canvas, authored)).center, authored);
  await expect.poll(originalError, { timeout: 15_000 }).toBeLessThanOrEqual(4);

  await display.selectOption("neutral");
  await expect.poll(async () => Math.min(...(await surfacePixels(canvas, authored)).center)).toBeGreaterThan(70);
  const neutral = await surfacePixels(canvas, authored);
  expect(neutral.count).toBe(0);
  expect(Math.max(...neutral.center) - Math.min(...neutral.center)).toBeLessThan(60);
  expect(colorDistance(neutral.center, neutral.background)).toBeGreaterThan(24);

  await display.selectOption("original");
  await expect.poll(originalError).toBeLessThanOrEqual(4);
});

for (const axis of ["Y", "Z"] as const) {
  test(`horizontal drags orbit a ${axis === "Y" ? "GLB" : "native scene"} around its ${axis} axis`, async ({ page }) => {
    const half: Triple = axis === "Y" ? [0.1, 1, 0.1] : [0.1, 0.1, 1];
    const color: Triple = axis === "Y" ? [192, 64, 32] : [175, 109, 142];
    if (axis === "Y") {
      const glb = boxGlbWithoutNormals(half, color);
      await serveEngineering(page, report("models/mast.glb", null, glb), undefined, glb);
    } else {
      const path = "results/mast.dat.h5";
      const format = "ansys/fluent-data-hdf5";
      await serveEngineering(page, report(path, format), scene(path, format, {
        geometry: boxMesh(half),
        objects: [{ id: "mast", name: "Mast", first_triangle: 0, triangle_count: 12 }],
        fields: [{ name: "Load", unit: "N", association: "face", values: Array<number>(12).fill(5) }],
      }));
    }
    await expect(page.getByRole("button", { name: "Fit all" })).toBeVisible({ timeout: 30_000 });
    if (axis === "Z") await page.getByLabel("Surface display").selectOption({ label: "Load · face · N" });
    const canvas = page.locator(".engineering-canvas canvas");
    await expect.poll(async () => (await surfacePixels(canvas, color)).height, { timeout: 15_000 }).toBeGreaterThan(100);
    const views = [await surfacePixels(canvas, color)];
    for (let turn = 0; turn < 4; turn++) {
      await canvas.scrollIntoViewIfNeeded();
      const box = (await canvas.boundingBox())!;
      const x = box.x + box.width * 0.2;
      const y = box.y + box.height / 2;
      await page.mouse.move(x, y);
      await page.mouse.down();
      await page.mouse.move(x + box.height * 0.147, y, { steps: 4 });
      await page.mouse.up();
      views.push(await surfacePixels(canvas, color));
    }
    const widths = views.map(({ width }) => width);
    expect(Math.max(...widths) - Math.min(...widths)).toBeGreaterThan(3);
    for (const { height } of views) {
      expect(height / views[0].height).toBeGreaterThan(0.95);
      expect(height / views[0].height).toBeLessThan(1.05);
    }
  });
}

test("an embedded image is shown without loading Fusion originals",async ({ page }) => {
  const path = "design/plate.f3d";
  const format = "native/fusion-design";
  const calls = await serveEngineering(page, report(path, format), scene(path, format, {
    image_png: Buffer.from(previewPng()).toString("base64"), units: null,
    warnings: ["Image only. Fusion geometry is unavailable."],
    objects: [{ id: "Manifest.dat", name: "Fusion document", first_triangle: 0, triangle_count: 0 }],
  }));
  const image = page.getByRole("img", { name: "Embedded snapshot preview" });
  await expect(image).toBeVisible();
  await expect.poll(() => image.evaluate((node) => (node as HTMLImageElement).naturalWidth)).toBe(WIDTH);
  await expect(page.locator(".engineering-canvas")).toHaveCount(0);
  await expect(page.getByText("Image only. Fusion geometry is unavailable.")).toBeVisible();
  expect(calls).toEqual([["formats/inspect", "main", path], ["formats/scene", PIN, path]]);
});

test("an external GLB texture is blocked and the original download stays available", async ({ page }) => {
  const requests: string[] = [];
  await page.route("https://invalid.example/**", (route) => {
    requests.push(route.request().url());
    return route.abort();
  });
  const glb = texturedGlb("https://invalid.example/texture.png");
  const path = "models/untrusted.glb";
  await serveEngineering(page, report(path, null, glb), undefined, glb);
  await expect(page.getByRole("alert")).toContainText("unsupported feature: uri", { timeout: 20_000 });
  await expect(page.getByRole("link", { name: "Download snapshot file" })).toHaveAttribute("href", new RegExp(`rev=${PIN}`));
  expect(requests).toEqual([]);
});

const NATIVE_FORMATS: [string, string, "y" | "z", string][] = [
  ["cad/housing.FCStd", "native/freecad", "z", "mm"], ["cad/bracket.SLDPRT", "native/solidworks-part", "y", "m"],
  ["scenes/rig.mb", "native/maya-binary", "y", "cm"], ["design/valve.f3d", "native/fusion-design", "z", "mm"],
  ["art/prop.blend", "native/blender", "z", "m"],
];
for (const [path, format, up_axis, units] of NATIVE_FORMATS) {
  test(`renders native 3D scene for ${path} with hide others, wireframe, focus, and stats`, async ({ page }) => {
    const calls = await serveEngineering(page, report(path, format), scene(path, format, {
      up_axis, units,
      geometry: { positions: [-2, -1, 0, 0, -1, 0, -2, 1, 0, 0, -1, 0, 2, -1, 0, 2, 1, 0], indices: [0, 1, 2, 3, 4, 5],
        vertex_colors: [1, 0, 0, 1, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0, 1, 0, 0, 1] },
      objects: [{ id: "part-a", name: "Left", first_triangle: 0, triangle_count: 1 },
        { id: "part-b", name: "Right", first_triangle: 1, triangle_count: 1 }],
    }));
    await expect(page.getByRole("button", { name: "Fit all" })).toBeVisible({ timeout: 25_000 });
    await expect(page.getByLabel("Model stats")).toHaveText(
      new RegExp(`Triangles\\s*2\\s*Vertices\\s*6\\s*Parts\\s*2\\s*Dimensions\\s*4 × 2 × 0 ${units}`),
    );
    const canvas = page.locator(".engineering-canvas canvas");
    await expect.poll(() => paintedPixels(canvas, "red"), { timeout: 15_000 }).toBeGreaterThan(200);
    await expect.poll(() => paintedPixels(canvas, "blue")).toBeGreaterThan(200);
    await partRow(page, "Left").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Hide others" }).click();
    await expect.poll(() => paintedPixels(canvas, "blue")).toBe(0);
    await canvas.click();
    await expect(partRow(page, "Right")).toHaveAttribute("aria-selected", "false");
    await partRow(page, "Left").click();
    await page.keyboard.press("f");
    await expect.poll(() => paintedPixels(canvas, "red")).toBeGreaterThan(200);
    const filled = await paintedPixels(canvas, "red");
    const wire = page.getByRole("button", { name: "Wireframe" });
    await wire.click();
    await expect(wire).toHaveAttribute("aria-pressed", "true");
    await expect.poll(() => paintedPixels(canvas, "red")).toBeLessThan(filled);
    await wire.click();
    await page.getByRole("button", { name: "Show all" }).click();
    await page.getByRole("button", { name: "Fit all" }).click();
    await expect.poll(() => paintedPixels(canvas, "blue")).toBeGreaterThan(200);
    expect(calls).toEqual([["formats/inspect", "main", path], ["formats/scene", PIN, path]]);
  });
}
