import { expect, test, type Locator, type Page } from "@playwright/test";
import type { FormatReport, FormatScene } from "../src/core/formatPreview";
import { boxMesh, type Triple } from "./engineeringFixtures";
import { mockRepoRoutes } from "./reviewFixtures";

test.setTimeout(75_000);
test.use({
  launchOptions: { args: ["--enable-unsafe-swiftshader"] },
  permissions: ["clipboard-read", "clipboard-write"],
  viewport: { width: 1440, height: 900 },
});

const PIN = "c".repeat(64);
const HASH = "d".repeat(64);
const PATH = "cad/gearbox.FCStd";

interface Box {
  name: string;
  at: Triple;
  half: Triple;
  color: Triple;
  material?: string;
  hidden?: boolean;
}

const RED: Triple = [1, 0, 0];
const GREEN: Triple = [0, 0.8, 0];
const BLUE: Triple = [0, 0, 1];
const GEARBOX: Box[] = [
  { name: "Housing", at: [-3, 0, 0], half: [1, 1, 1], color: RED, material: "Cast iron" },
  { name: "Shaft", at: [0, 0, 0], half: [1, 1, 1], color: GREEN, material: "Steel" },
  { name: "Cover", at: [3, 0, 0], half: [1, 1, 1], color: BLUE, material: "Aluminium" },
  ...Array.from({ length: 11 }, (_, index): Box => ({
    name: `Bolt ${index + 1}`, at: [-5 + index, 0, 2], half: [0.2, 0.2, 0.2], color: [0.5, 0.5, 0.5], material: "Steel",
  })),
];

const ON_GROUND: Box[] = [
  { name: "Ground", at: [0, 0, -4], half: [12_000, 12_000, 0.01], color: GREEN },
  { name: "Body", at: [0, 0, 0], half: [8, 4, 3], color: RED },
  { name: "Head", at: [10, 0, 2], half: [2, 2, 2], color: RED },
  { name: "Tail", at: [-11, 0, 0], half: [3, 1, 1], color: RED },
  { name: "Control box", at: [0, 0, 0], half: [14, 6, 5], color: BLUE, hidden: true },
];

function assembly(boxes: Box[]): Pick<FormatScene, "geometry" | "objects"> {
  const meshes = boxes.map(({ half }) => boxMesh(half));
  return {
    geometry: {
      positions: meshes.flatMap(({ positions }, part) => positions.map((value, index) => value + boxes[part].at[index % 3])),
      indices: meshes.flatMap(({ indices }, part) => indices.map((index) => index + part * 8)),
      vertex_colors: boxes.flatMap(({ color }) => Array.from({ length: 8 }, () => color).flat()),
    },
    objects: boxes.map(({ name, material, hidden }, part) => ({
      id: `object-${part}`, name, material, first_triangle: part * 12, triangle_count: 12, properties: { Layer: part % 3, ...(hidden && { viewport_hidden: true }) },
    })),
  };
}

async function openScene(page: Page, change: Partial<FormatScene>, failure?: string) {
  const report: FormatReport = {
    schema: "talos.inspection.v1", snapshot: PIN, path: PATH, content_hash: HASH, size_bytes: 48_212,
    format_id: "native/freecad", format_version: "1", confidence: "confirmed", status: "ok", reader: null,
    units: { length: "mm" }, candidates: [], warnings: [], metadata: {}, references: [],
  };
  const scene: FormatScene = {
    schema: "talos.scene.v1", snapshot: PIN, content_hash: HASH, path: PATH, format_id: "native/freecad",
    provenance: "freecad-cached-brep", units: "mm", objects: [], warnings: [], ...change,
  };
  await mockRepoRoutes(page, {
    handleOperation: async (route, _url, operation) => {
      if (operation === "formats/inspect") await route.fulfill({ json: report });
      else if (operation === "formats/scene") {
        await route.fulfill(failure ? { status: 422, json: { detail: failure } } : { json: scene });
      } else return false;
      return true;
    },
  });
  await page.goto(`/wing/blob/main/${PATH}`);
}

const grid = (page: Page) => page.getByRole("grid", { name: "Parts" });
const row = (page: Page, index: number) => grid(page).locator(`[data-row-id="${index}"]`);
const names = (page: Page) => grid(page).locator("td.outliner-name").allTextContents();
const menuItem = (page: Page, name: string) => page.getByRole("menu").getByRole("menuitem", { name });

async function ready(page: Page) {
  await expect(page.getByRole("button", { name: "Fit all" })).toBeVisible({ timeout: 25_000 });
  const canvas = page.locator(".engineering-canvas canvas");
  await canvas.scrollIntoViewIfNeeded();
  const box = (await canvas.boundingBox())!;
  return {
    canvas,
    center: { x: box.x + box.width / 2, y: box.y + box.height / 2 },
    empty: { x: box.x + 12, y: box.y + box.height - 12 },
  };
}

async function columns(canvas: Locator) {
  const screenshot = (await canvas.screenshot()).toString("base64");
  return canvas.evaluate(async (_node, encoded) => {
    const bytes = Uint8Array.from(atob(encoded), (character) => character.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([bytes], { type: "image/png" }));
    const context = new OffscreenCanvas(bitmap.width, bitmap.height).getContext("2d")!;
    context.drawImage(bitmap, 0, 0);
    const pixels = context.getImageData(0, 0, bitmap.width, bitmap.height).data;
    const found = { red: { count: 0, x: 0 }, green: { count: 0, x: 0 }, blue: { count: 0, x: 0 } };
    for (let at = 0; at < pixels.length; at += 4) {
      const color = Array.from(pixels.slice(at, at + 3));
      const channel = color.findIndex((value, index) => value > 70 && color.every((other, i) => i === index || value > other + 80));
      if (channel < 0) continue;
      const entry = [found.red, found.green, found.blue][channel];
      entry.count++;
      entry.x += (at / 4) % bitmap.width / bitmap.width;
    }
    for (const entry of Object.values(found)) entry.x = entry.count ? entry.x / entry.count : -1;
    return found;
  }, screenshot);
}

test("the outliner sorts, filters and toggles parts", async ({ page }) => {
  await openScene(page, assembly(GEARBOX));
  const { canvas } = await ready(page);
  await expect(grid(page)).toHaveAttribute("aria-rowcount", "15");
  expect((await names(page)).slice(0, 4)).toEqual(["Housing", "Shaft", "Cover", "Bolt 1"]);
  expect((await row(page, 0).boundingBox())!.height).toBe(28);

  await page.getByRole("button", { name: /^Name/ }).click();
  await expect.poll(async () => (await names(page)).slice(0, 11))
    .toEqual(Array.from({ length: 11 }, (_, index) => `Bolt ${index + 1}`));

  const filter = page.getByRole("searchbox", { name: "Filter parts" });
  await filter.click();
  await page.keyboard.type("housing");
  await expect.poll(() => names(page)).toEqual(["Housing"]);
  await expect(page.getByRole("status").filter({ hasText: "1 of 14" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Wireframe" })).toHaveAttribute("aria-pressed", "false");
  await expect.poll(async () => (await columns(canvas)).red.count).toBeGreaterThan(500);
  await filter.fill("");

  const eye = page.getByRole("button", { name: "Cover visible" });
  await eye.click();
  await expect(eye).toHaveAttribute("aria-pressed", "false");
  await expect(row(page, 2)).toHaveAttribute("aria-selected", "false");
  await expect.poll(async () => (await columns(canvas)).blue.count).toBe(0);
  await page.getByRole("button", { name: "Show all" }).click();
  await expect.poll(async () => (await columns(canvas)).blue.count).toBeGreaterThan(500);
});

test("the canvas and the outliner share one selection and one part menu", async ({ page }) => {
  await openScene(page, assembly(GEARBOX));
  const { canvas, center, empty } = await ready(page);
  await page.mouse.click(center.x, center.y);
  await expect(row(page, 1)).toHaveAttribute("aria-selected", "true");
  await expect(page.getByLabel("Selected part properties")).toContainText("Steel");

  await row(page, 0).click({ modifiers: ["ControlOrMeta"] });
  await page.keyboard.down("Control");
  await page.mouse.click(center.x, center.y);
  await page.keyboard.up("Control");
  await expect(row(page, 1)).toHaveAttribute("aria-selected", "false");
  await expect(row(page, 0)).toHaveAttribute("aria-selected", "true");
  await page.mouse.click(empty.x, empty.y);
  await expect(row(page, 0)).toHaveAttribute("aria-selected", "false");

  await page.mouse.click(center.x, center.y, { button: "right" });
  await expect(page.getByRole("menu", { name: "Shaft" })).toBeVisible();
  await expect(row(page, 1)).toHaveAttribute("aria-selected", "true");
  const inCanvas = await page.getByRole("menu").locator("[data-menu-item]").evaluateAll((items) => items.map((item) => item.getAttribute("data-menu-item")));
  await menuItem(page, "Copy properties").click();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toBe(
    "Property\tValue\nName\tShaft\nSource ID\tobject-1\nMaterial\tSteel\nTriangles\t12\nLayer\t1",
  );

  await row(page, 1).click({ button: "right" });
  const inList = await page.getByRole("menu").locator("[data-menu-item]").evaluateAll((items) => items.map((item) => item.getAttribute("data-menu-item")));
  expect(inCanvas.slice(0, inList.length)).toEqual(inList);
  expect(inCanvas.slice(inList.length)).toEqual(["fit", "front", "back", "left", "right", "top", "bottom", "iso", "wireframe"]);
  await page.getByRole("menu").locator('[data-menu-item="hide"]').click();
  await expect.poll(async () => (await columns(canvas)).green.count).toBe(0);
  await page.mouse.click(center.x, center.y);
  await expect(row(page, 1)).toHaveAttribute("aria-selected", "false");

  await row(page, 0).click();
  await row(page, 2).click({ modifiers: ["Shift"] });
  await row(page, 2).click({ button: "right" });
  await expect(page.getByRole("menu", { name: "3 parts" })).toBeVisible();
  await expect(menuItem(page, "Hide 2 parts")).toBeVisible();
});

test("picking a part far down the list or outside the filter reveals its row", async ({ page }) => {
  await openScene(page, assembly(GEARBOX));
  const { center } = await ready(page);
  const last = row(page, 13);
  await last.scrollIntoViewIfNeeded();
  await last.click();
  await page.keyboard.press("f");
  await grid(page).evaluate((node) => { node.parentElement!.scrollTop = 0; });
  await page.getByRole("searchbox", { name: "Filter parts" }).fill("housing");
  await expect(last).toHaveCount(0);
  await page.mouse.click(center.x, center.y);
  await expect(last).toBeInViewport();
  await expect(last).toHaveAttribute("aria-selected", "true");
  await expect(page.getByRole("searchbox", { name: "Filter parts" })).toHaveValue("");
});

test("right-drags pan without a menu and empty space offers only the view", async ({ page }) => {
  await page.addInitScript(() => {
    const seen: boolean[] = [];
    Object.assign(window, { seen });
    window.addEventListener("contextmenu", (event) => setTimeout(() => seen.push(event.defaultPrevented)), true);
  });
  await openScene(page, assembly(GEARBOX));
  const { canvas, center, empty } = await ready(page);
  const before = await columns(canvas);
  await page.mouse.move(center.x, center.y);
  await page.mouse.down({ button: "right" });
  await expect(page.getByRole("menu")).toHaveCount(0);
  await page.mouse.move(center.x + 120, center.y, { steps: 5 });
  await page.mouse.up({ button: "right" });
  await expect(page.getByRole("menu")).toHaveCount(0);
  await expect.poll(async () => (await columns(canvas)).green.x).toBeGreaterThan(before.green.x + 0.05);

  await page.mouse.click(empty.x, empty.y, { button: "right" });
  await expect(page.getByRole("menu", { name: "View" })).toBeVisible();
  await expect(menuItem(page, "Copy name")).toHaveCount(0);
  await page.locator('[data-menu-item="fit"]').click();
  await expect.poll(async () => Math.abs((await columns(canvas)).green.x - before.green.x)).toBeLessThan(0.02);
  expect(await page.evaluate(() => (window as unknown as { seen: boolean[] }).seen)).toEqual([true, true]);
});

test("viewport keys change the view and visibility", async ({ page }) => {
  await openScene(page, assembly(GEARBOX));
  const { canvas, center } = await ready(page);
  await page.mouse.click(center.x, center.y);
  await page.keyboard.press("1");
  await expect.poll(async () => { const { red, blue } = await columns(canvas); return red.x < 0.4 && blue.x > 0.6; }).toBe(true);
  await page.keyboard.press("Control+1");
  await expect.poll(async () => { const { red, blue } = await columns(canvas); return red.x > 0.6 && blue.x < 0.4; }).toBe(true);
  await page.keyboard.press("3");
  await expect.poll(async () => { const { red, blue } = await columns(canvas); return red.count === 0 && blue.count > 500; }).toBe(true);
  await page.keyboard.press("Control+3");
  await expect.poll(async () => { const { red, blue } = await columns(canvas); return blue.count === 0 && red.count > 500; }).toBe(true);
  await page.keyboard.press("7");
  await expect.poll(async () => { const { red, blue } = await columns(canvas); return red.x < 0.4 && blue.x > 0.6; }).toBe(true);

  await page.keyboard.press("Shift+H");
  await expect.poll(async () => { const { red, green, blue } = await columns(canvas); return !red.count && !blue.count && green.count > 200; }).toBe(true);
  const small = (await columns(canvas)).green.count;
  await page.keyboard.press("f");
  await expect.poll(async () => (await columns(canvas)).green.count).toBeGreaterThan(small * 2);
  await page.keyboard.press("Alt+H");
  await page.keyboard.press("Home");
  await expect.poll(async () => (await columns(canvas)).red.count).toBeGreaterThan(200);
  await page.keyboard.press("h");
  await expect.poll(async () => (await columns(canvas)).green.count).toBe(0);
  await page.keyboard.press("z");
  await expect(page.getByRole("button", { name: "Wireframe" })).toHaveAttribute("aria-pressed", "true");
});

test("20,000 parts keep a bounded list that keyboard and canvas can reach", async ({ page }) => {
  const count = 20_000;
  const side = 200;
  const corners = [[0, 0], [0.8, 0], [0, 0.8]];
  await openScene(page, {
    geometry: {
      positions: Array.from({ length: count }, (_, part) => corners.flatMap(([x, y]) => [part % side + x, Math.floor(part / side) + y, 0])).flat(),
      indices: Array.from({ length: count * 3 }, (_, index) => index),
    },
    objects: Array.from({ length: count }, (_, part) => ({ id: `n${part}`, name: `Part ${part + 1}`, first_triangle: part, triangle_count: 1 })),
  });
  const { center } = await ready(page);
  const rows = grid(page).locator("tr[data-row-id]");
  expect(await rows.count()).toBeLessThan(60);
  await rows.first().click();
  await page.keyboard.press("End");
  await expect(row(page, count - 1)).toBeInViewport();
  await expect(row(page, count - 1)).toBeFocused();
  expect(await rows.count()).toBeLessThan(60);
  await page.keyboard.press("Shift+H");
  await expect(page.getByRole("status").filter({ hasText: "19,999 hidden" })).toBeVisible();
  await page.keyboard.press("Alt+H");
  await page.keyboard.press("7");
  let offset = 0;
  await expect(async () => {
    await page.mouse.click(center.x + offset, center.y + 2 * offset++);
    await expect(rows.and(page.locator('[aria-selected="true"]'))).toBeInViewport({ timeout: 500 });
  }).toPass({ timeout: 10_000 });
});

test("a saved scene opens on its model, with source-hidden parts off and the ground reachable", async ({ page }) => {
  await openScene(page, assembly(ON_GROUND));
  const { canvas, center } = await ready(page);
  const status = page.getByRole("region", { name: "Parts" }).getByRole("status");
  await expect(status).toHaveText("5 · 1 hidden in the source file");
  await expect.poll(async () => (await columns(canvas)).red.count).toBeGreaterThan(10_000);
  const first = await columns(canvas);
  expect(first.blue.count).toBe(0);
  await row(page, 4).click();
  await expect(page.getByLabel("Selected part properties")).toContainText("Layer");
  await expect(page.getByLabel("Selected part properties")).not.toContainText("viewport_hidden");
  await page.keyboard.press("Escape");

  await page.mouse.move(center.x, center.y);
  for (let tick = 0; tick < 120; tick++) await page.mouse.wheel(0, 100);
  await expect.poll(async () => (await columns(canvas)).green.count, { timeout: 15_000 }).toBeLessThan(first.green.count * 0.7);
  const far = await columns(canvas);
  expect(far.red.count).toBe(0);
  expect(far.green.count).toBeGreaterThan(first.green.count * 0.2);
  for (let tick = 0; tick < 120; tick++) await page.mouse.wheel(0, -100);
  await expect.poll(async () => Math.abs((await columns(canvas)).red.count / first.red.count - 1), { timeout: 15_000 })
    .toBeLessThan(0.02);

  await page.locator(".engineering-canvas").focus();
  await page.keyboard.press("1");
  await expect.poll(async () => (await columns(canvas)).red.count).toBeGreaterThan(10_000);
  await page.keyboard.press("Home");
  await expect.poll(async () => (await columns(canvas)).red.count).toBe(0);
  await row(page, 1).click();
  await page.keyboard.press("f");
  await expect.poll(async () => (await columns(canvas)).red.count).toBeGreaterThan(10_000);
  await page.getByRole("button", { name: "Show all" }).click();
  await expect(status).toHaveText("5");
  await expect.poll(async () => (await columns(canvas)).blue.count).toBeGreaterThan(10_000);
  await page.getByRole("button", { name: "Body visible" }).click();
  await expect(status).toHaveText("5 · 1 hidden");
});

test("a narrow outliner keeps part names readable", async ({ page }) => {
  await page.setViewportSize({ width: 360, height: 780 });
  await openScene(page, assembly(GEARBOX));
  await ready(page);
  const name = row(page, 0).locator("td.outliner-name");
  await name.scrollIntoViewIfNeeded();
  expect(await name.evaluate((node) => node.scrollWidth <= node.clientWidth)).toBe(true);
  await expect(row(page, 0).locator("td.outliner-material")).toBeHidden();
  await expect(row(page, 0).getByRole("button", { name: "Housing actions" })).toBeInViewport();
  expect((await row(page, 0).boundingBox())!.height).toBe(28);
  expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(360);
});

test("a failed scene leads with its reason", async ({ page }) => {
  await openScene(page, {}, "no_3d_geometry: FreeCAD document contains no cached 3D shapes or supported primitives");
  await expect(page.getByRole("alert")).toContainText("FreeCAD document contains no cached 3D shapes");
  await page.getByText("Link an exported GLB instead").click();
  await page.getByRole("button", { name: "Copy descriptor" }).click();
  await expect.poll(async () => JSON.parse(await page.evaluate(() => navigator.clipboard.readText())))
    .toMatchObject({ schema: "talos.preview-link.v1", source_hash: HASH, glb_path: "exports/gearbox.glb" });
});
