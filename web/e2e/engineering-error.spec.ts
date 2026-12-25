import { expect, test, type Locator, type Page } from "@playwright/test";
import type { FormatReport, FormatScene } from "../src/core/formatPreview";
import { boxMesh } from "./engineeringFixtures";
import { mockRepoRoutes } from "./reviewFixtures";

const PIN = "c".repeat(64);
const HASH = "d".repeat(64);

async function openFailedScene(page: Page, path: string, format: string | null) {
  const report: FormatReport = {
    schema: "talos.inspection.v1", snapshot: PIN, path, content_hash: HASH, size_bytes: 128,
    format_id: format, format_version: "1", confidence: "confirmed", status: "ok", reader: null,
    units: { length: "mm" }, candidates: [], warnings: [], metadata: {}, references: [],
  };
  await mockRepoRoutes(page, {
    handleOperation: async (route, _url, operation) => {
      if (operation === "formats/inspect") {
        await route.fulfill({ json: report });
        return true;
      }
      if (operation === "formats/scene") {
        await route.fulfill({ status: 422, json: { detail: "no_3d_geometry: the source has no renderable surfaces." } });
        return true;
      }
      return false;
    },
  });
  await page.goto(`/wing/blob/main/${path}`);
}

async function paintedWidth(canvas: Locator, color: "red" | "blue") {
  const screenshot = (await canvas.screenshot()).toString("base64");
  return canvas.evaluate(async (_node, { screenshot, color }) => {
    const bytes = Uint8Array.from(atob(screenshot), (character) => character.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    const image = new OffscreenCanvas(bitmap.width, bitmap.height);
    const context = image.getContext("2d")!;
    context.drawImage(bitmap, 0, 0);
    const pixels = context.getImageData(0, 0, image.width, image.height).data;
    bitmap.close();
    let left = image.width;
    let right = -1;
    let top = image.height;
    let bottom = -1;
    for (let at = 0; at < pixels.length; at += 4) {
      const red = pixels[at];
      const blue = pixels[at + 2];
      if (color === "red" ? red < 100 || red < blue + 30 : blue < 100 || blue < red + 30) continue;
      const x = (at / 4) % image.width;
      const y = Math.floor(at / 4 / image.width);
      left = Math.min(left, x);
      right = Math.max(right, x);
      top = Math.min(top, y);
      bottom = Math.max(bottom, y);
    }
    if (right < left) return { width: 0, height: 0 };
    return { width: (right - left + 1) / image.width, height: (bottom - top + 1) / image.height };
  }, { screenshot, color });
}

for (const path of ["results/empty.cdb", "cad/empty.p21"]) {
  test(`eligible ${path.split(".").at(-1)} errors explain linked GLB recovery`, async ({ page }) => {
    await openFailedScene(page, path, null);
    const alert = page.getByRole("alert");
    await expect(alert).toContainText("no_3d_geometry: the source has no renderable surfaces.");
    await expect(page.getByText(`${path}.talos-preview.json`, { exact: false })).toBeVisible();
    await expect(page.getByText("separate JSON descriptor")).toBeVisible();
    await expect(page.getByText("talos.preview-link.v1")).toBeVisible();
    await expect(page.getByRole("link", { name: "Read the linked GLB guide" })).toHaveAttribute(
      "href", "https://docs.talosci.com/modelling/models-and-formats/#link-an-export-or-result",
    );
    await expect(page.getByRole("button", { name: "Retry preview" })).toBeVisible();
    await expect(page.getByText("File inspection", { exact: true })).toBeVisible();
    await expect(page.getByRole("link", { name: "Download snapshot file" })).toHaveAttribute("href", new RegExp(`rev=${PIN}`));
    if (path.endsWith(".cdb")) {
      await page.getByRole("button", { name: "Retry preview" }).click();
      await expect(alert).toContainText("no_3d_geometry: the source has no renderable surfaces.");
    }
  });
}

test("does not suggest linked GLB companions for non-native scene errors", async ({ page }) => {
  await openFailedScene(page, "results/unsupported.dat.h5", "ansys/fluent-data-hdf5");
  await expect(page.getByRole("alert")).toContainText("no_3d_geometry");
  await expect(page.getByText(".talos-preview.json", { exact: false })).toHaveCount(0);
});

test("keeps part picking and isolation ranges aligned after native crease splits", async ({ page }) => {
  const path = "cad/box.SLDPRT";
  const report: FormatReport = {
    schema: "talos.inspection.v1", snapshot: PIN, path, content_hash: HASH, size_bytes: 128,
    format_id: "native/solidworks-part", format_version: "1", confidence: "confirmed", status: "ok",
    reader: null, units: { length: "mm" }, candidates: [], warnings: [], metadata: {}, references: [],
  };
  const scene: FormatScene = {
    schema: "talos.scene.v1", snapshot: PIN, path, content_hash: HASH, format_id: report.format_id!,
    provenance: "fixture", units: "mm", warnings: [], geometry: boxMesh([1, 1, 1]),
    objects: [
      { id: "first", name: "First shell", first_triangle: 0, triangle_count: 6 },
      { id: "second", name: "Second shell", first_triangle: 6, triangle_count: 6 },
    ],
    fields: [{ name: "Face code", association: "face", unit: null, values: Array.from({ length: 12 }, (_, face) => face) }],
  };
  await mockRepoRoutes(page, {
    handleOperation: async (route, _url, operation) => {
      if (operation === "formats/inspect") {
        await route.fulfill({ json: report });
        return true;
      }
      if (operation === "formats/scene") {
        await route.fulfill({ json: scene });
        return true;
      }
      return false;
    },
  });
  await page.goto(`/wing/blob/main/${path}`);
  await expect(page.getByRole("button", { name: "Fit model" })).toBeVisible({ timeout: 25_000 });
  const field = page.getByLabel("Surface display");
  await field.selectOption({ label: "Face code · face" });
  const part = page.getByRole("combobox", { name: "Part", exact: true });
  const isolate = page.getByRole("button", { name: "Isolate part" });
  const canvas = page.locator(".engineering-canvas canvas");
  for (const [index, firstTriangle, lastTriangle] of [[0, 1, 6], [1, 7, 12]]) {
    await part.selectOption(String(index));
    if (await isolate.getAttribute("aria-pressed") !== "true") await isolate.click();
    await expect(isolate).toHaveAttribute("aria-pressed", "true");
    const bounds = (await canvas.boundingBox())!;
    await page.mouse.click(bounds.x + bounds.width / 2, bounds.y + bounds.height / 2);
    await expect(part).toHaveValue(String(index));
    const legend = await page.getByLabel("Field legend").innerText();
    const face = Number(legend.match(/Triangle (\d+)/)?.[1]);
    expect(face).toBeGreaterThanOrEqual(firstTriangle);
    expect(face).toBeLessThanOrEqual(lastTriangle);
  }
});

test("fills perspective bounds for a long native assembly and refits focused parts", async ({ page }) => {
  const path = "cad/beam.SLDPRT";
  const beam = boxMesh([4, 0.3, 0.3]);
  const detail = boxMesh([0.25, 0.25, 0.25]);
  const report: FormatReport = {
    schema: "talos.inspection.v1", snapshot: PIN, path, content_hash: HASH, size_bytes: 128,
    format_id: "native/solidworks-part", format_version: "1", confidence: "confirmed", status: "ok",
    reader: null, units: { length: "mm" }, candidates: [], warnings: [], metadata: {}, references: [],
  };
  const scene: FormatScene = {
    schema: "talos.scene.v1", snapshot: PIN, path, content_hash: HASH, format_id: report.format_id!,
    provenance: "fixture", units: "mm", warnings: [],
    geometry: {
      positions: [...beam.positions, ...detail.positions.map((value, index) => value + (index % 3 === 0 ? 4.5 : 0))],
      indices: [...beam.indices, ...detail.indices.map((index) => index + beam.positions.length / 3)],
      vertex_colors: [...Array.from({ length: 8 }, () => [0, 0, 1]).flat(), ...Array.from({ length: 8 }, () => [1, 0, 0]).flat()],
    },
    objects: [
      { id: "beam", name: "Beam", first_triangle: 0, triangle_count: 12 },
      { id: "detail", name: "Detail", first_triangle: 12, triangle_count: 12 },
    ],
  };
  await mockRepoRoutes(page, {
    handleOperation: async (route, _url, operation) => {
      if (operation === "formats/inspect") {
        await route.fulfill({ json: report });
        return true;
      }
      if (operation === "formats/scene") {
        await route.fulfill({ json: scene });
        return true;
      }
      return false;
    },
  });
  await page.goto(`/wing/blob/main/${path}`);
  await expect(page.getByRole("button", { name: "Fit model" })).toBeVisible({ timeout: 25_000 });
  const canvas = page.locator(".engineering-canvas canvas");
  await expect.poll(async () => (await paintedWidth(canvas, "blue")).width, { timeout: 15_000 }).toBeGreaterThan(0.55);
  const part = page.getByRole("combobox", { name: "Part", exact: true });
  await part.selectOption({ label: "Detail" });
  const beforeFocus = await paintedWidth(canvas, "red");
  expect(Math.max(beforeFocus.width, beforeFocus.height)).toBeLessThan(0.3);
  await page.getByRole("button", { name: "Focus part" }).click();
  await expect.poll(async () => {
    const bounds = await paintedWidth(canvas, "red");
    return Math.max(bounds.width, bounds.height);
  }, { timeout: 15_000 }).toBeGreaterThan(0.5);
  await page.setViewportSize({ width: 360, height: 780 });
  await expect.poll(async () => {
    const bounds = await paintedWidth(canvas, "red");
    return Math.max(bounds.width, bounds.height);
  }, { timeout: 15_000 }).toBeGreaterThan(0.5);
});
