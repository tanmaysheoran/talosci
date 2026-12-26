import { expect, test, type Locator, type Page, type Route } from "@playwright/test";
import { encodePreview, sheetMesh } from "../src/core/previewFixture";
import type { PreviewMeshData } from "../src/types";
import { BASE_SHA, HEAD_SHA, mockRepoRoutes, PRIMARY_MESH, reviewDiff } from "./reviewFixtures";
import { selectCompareMode } from "./workspace";

test.setTimeout(90_000);
test.use({ launchOptions: { args: ["--enable-unsafe-swiftshader"] }, reducedMotion: "reduce" });

test("3D review controls remain clickable in a stacked inspector", async ({ page }) => {
  await page.setViewportSize({ width: 1050, height: 850 });
  const original = PRIMARY_MESH;
  const alternate = "build/second-wing.stl";
  const meshes: Record<string, { base: PreviewMeshData; head: PreviewMeshData }> = {
    [original]: { base: sheetMesh(16), head: sheetMesh(20) },
    [alternate]: { base: sheetMesh(32), head: sheetMesh(40) },
  };
  await mockRepoRoutes(page, {
    diff: reviewDiff([original, alternate]),
    reportMarkdown: "## Geometry review\n\nThis is the review fixture.",
    handleOperation: async (route, url, operation) => {
      if (operation !== "mesh/preview") return false;
      const path = url.searchParams.get("path") ?? original;
      const rev = url.searchParams.get("rev") ?? HEAD_SHA;
      const isBase = rev === "main" || rev === BASE_SHA;
      const pair = meshes[path] ?? meshes[original];
      await binary(route, isBase ? pair.base : pair.head, isBase ? BASE_SHA : HEAD_SHA);
      return true;
    },
  });
  await page.goto("/wing/compare/main...topic");
  await selectCompareMode(page, "Review");

  const mesh = page.getByLabel("Mesh file");
  await expect(mesh).toHaveValue(original);
  await mesh.selectOption(alternate);
  await expect(mesh).toHaveValue(alternate);
  await expect(page.getByRole("group", { name: "Preview detail" })).toBeVisible();

  const front = page.getByRole("button", { name: "Front", exact: true });
  await expect(front).toBeEnabled();
  await page.locator(".cad-canvas-mount").focus();
  await page.keyboard.press("1");
  await expect(front).toHaveAttribute("aria-pressed", "true");
  const wire = page.getByRole("button", { name: "Wire", exact: true });
  await wire.click();
  await expect(wire).toHaveAttribute("aria-pressed", "true");

  const height = () => page.locator(".cad-viewport").evaluate((el) => el.clientHeight);
  const initial = await height();
  expect(initial).toBeGreaterThan(300);
  await page.getByRole("button", { name: "Expand", exact: true }).click();
  await expect.poll(height, { timeout: 20_000 }).toBeGreaterThan(initial);

  await page.getByRole("button", { name: "PR Report", exact: true }).click();
  const report = page.getByRole("dialog");
  await expect(report).toBeVisible();
  await expect(report.getByRole("button", { name: "Copy", exact: true })).toBeEnabled();
  await page.keyboard.press("Escape");
  await expect(report).toHaveCount(0);
});

const ROWS = 354;
const ORIGINAL = 2 * ROWS * ROWS;
const MAIN_PIN = "a".repeat(64);
const TOPIC_PIN = "b".repeat(64);
const tierOf = (query: URLSearchParams) => (query.get("original") === "true" ? "original" : query.get("max_triangles")!);

function originalSheet([r, g, b]: [number, number, number]): PreviewMeshData {
  const side = ROWS + 1;
  const vertex_count = side * side;
  const positions = new Float32Array(vertex_count * 3);
  const normals = new Float32Array(positions.length);
  const vertex_colors = new Float32Array(positions.length);
  const indices = new Uint32Array(ORIGINAL * 3);
  for (let y = 0; y < side; y++) {
    for (let x = 0; x < side; x++) {
      const at = (y * side + x) * 3;
      positions[at] = 400 * x / ROWS;
      positions[at + 1] = 400 * y / ROWS;
      normals[at + 2] = 1;
      vertex_colors[at] = r;
      vertex_colors[at + 1] = g;
      vertex_colors[at + 2] = b;
      if (x >= ROWS || y >= ROWS) continue;
      const vertex = y * side + x;
      const triangle = (y * ROWS + x) * 6;
      indices.set([vertex, vertex + 1, vertex + side, vertex + side, vertex + 1, vertex + side + 1], triangle);
    }
  }
  return {
    original_triangle_count: ORIGINAL, preview_triangle_count: indices.length / 3, vertex_count, decimated: false,
    bbox_min: [0, 0, 0], bbox_max: [400, 400, 0], positions, normals, indices, vertex_colors,
  };
}

function tierMesh(query: URLSearchParams, color: [number, number, number] = [0, 0, 1]): PreviewMeshData {
  const tier = tierOf(query);
  if (tier === "original" || Number(tier) >= ORIGINAL) return originalSheet(color);
  return sheetMesh(tier === "50000" ? 20 : 40, ORIGINAL, color);
}

const binary = (route: Route, mesh: PreviewMeshData, snapshot = MAIN_PIN) =>
  route.fulfill({
    contentType: "application/octet-stream",
    headers: { "X-Talos-Snapshot": snapshot },
    body: Buffer.from(encodePreview(mesh)),
  });

async function serveLive(page: Page, preview: (route: Route, query: URLSearchParams) => Promise<unknown>) {
  const requests: URLSearchParams[] = [];
  await page.addInitScript(() => Object.defineProperty(navigator, "deviceMemory", { value: 8, configurable: true }));
  await mockRepoRoutes(page, {
    handleOperation: async (route, url, operation) => {
      if (operation !== "mesh/preview") return false;
      if (tierOf(url.searchParams) !== "50000" || !requests.some((query) => query.toString() === url.searchParams.toString())) {
        requests.push(url.searchParams);
      }
      await preview(route, url.searchParams);
      return true;
    },
  });
  return { requests, tiers: () => requests.map(tierOf) };
}

test("a live model gains detail without moving the camera and honors the chosen detail", async ({ page }) => {
  let release = () => {};
  const held = new Promise<void>((resolve) => { release = resolve; });
  const { tiers, requests } = await serveLive(page, async (route, query) => {
    if (tierOf(query) === "250000") await held;
    return binary(route, tierMesh(query, [1, 0, 0]));
  });
  await page.goto("/wing/blob/main/parts/bracket.stl");

  const viewport = page.locator(".cad-viewport");
  const status = viewport.locator(".cad-specimen-meta");
  await expect(status).toContainText(`Preview · 20 of ${ORIGINAL.toLocaleString("en-US")} triangles`);
  await expect(viewport.getByText("Loading more detail…")).toBeVisible();
  const front = viewport.getByRole("button", { name: "Front", exact: true });
  await front.click();
  await expect(front).toHaveAttribute("aria-pressed", "true");

  release();
  await expect(status).toContainText(`Original · ${ORIGINAL.toLocaleString("en-US")} triangles`, { timeout: 25_000 });
  await expect(front).toHaveAttribute("aria-pressed", "true");
  await expect(viewport.getByText("Loading more detail…")).toHaveCount(0);
  expect(tiers()).toEqual(["50000", "250000", "1000000"]);
  expect(requests.map((query) => query.get("rev"))).toEqual(["main", MAIN_PIN, MAIN_PIN]);

  const colors = viewport.getByRole("group", { name: "Surface color" });
  await expect(colors.getByRole("button", { name: "Source colors" })).toHaveAttribute("aria-pressed", "true");
  await colors.getByRole("button", { name: "Neutral" }).click();
  await expect(colors.getByRole("button", { name: "Neutral" })).toHaveAttribute("aria-pressed", "true");

  const detail = viewport.getByRole("group", { name: "Preview detail" });
  await detail.getByRole("button", { name: "Original", exact: true }).click();
  await expect(detail.getByRole("button", { name: "Original", exact: true })).toHaveAttribute("aria-pressed", "true");
  expect(tiers()).toHaveLength(3);
  await expect(viewport).not.toContainText("WebGL error:");
});

test("choosing another detail cancels the request in progress", async ({ page }) => {
  const { tiers } = await serveLive(page, async (route, query) => {
    if (tierOf(query) === "250000") return undefined;
    return binary(route, tierMesh(query));
  });
  const cancelled = page.waitForEvent("requestfailed", (request) => request.url().includes("max_triangles=250000"));
  await page.goto("/wing/blob/main/parts/bracket.stl");
  const viewport = page.locator(".cad-viewport");
  await expect(viewport.getByText("Loading more detail…")).toBeVisible();
  await viewport.getByRole("button", { name: "High", exact: true }).click();
  await cancelled;
  await expect(viewport.locator(".cad-specimen-meta")).toContainText(`Original · ${ORIGINAL.toLocaleString("en-US")} triangles`, { timeout: 25_000 });
  expect(tiers()).toEqual(["50000", "250000", "1000000"]);
});

test("a server without binary previews still shows its JSON preview", async ({ page }) => {
  const { tiers } = await serveLive(page, (route, query) =>
    route.fulfill({ json: sheetMesh(Number(query.get("max_triangles")) / 5_000, ORIGINAL) }));
  await page.goto("/wing/blob/main/parts/bracket.stl");
  const viewport = page.locator(".cad-viewport");
  await expect(viewport.locator(".cad-specimen-meta")).toContainText(`Preview · 40 of ${ORIGINAL.toLocaleString("en-US")} triangles`);
  await expect(viewport.getByText("The original exceeds the preview limit")).toBeVisible();
  expect(tiers()).toEqual(["50000", "200000"]);
});

const BLUE_SHEET: PreviewMeshData = {
  ...sheetMesh(2, 2, [0, 0, 1]),
  positions: [0, 0, 0, 400, 0, 0, 0, 400, 0, 0, 400, 0, 400, 0, 0, 400, 400, 0],
};

test("right-clicking a model offers views, display options and the point under the pointer", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.setViewportSize({ width: 1280, height: 900 });
  await serveLive(page, (route) => binary(route, BLUE_SHEET));
  await page.goto("/wing/blob/main/parts/bracket.stl");
  const viewport = page.locator(".cad-viewport");
  const mount = viewport.locator(".cad-canvas-mount");
  await expect(viewport.locator(".cad-specimen-meta")).toContainText("2 triangles", { timeout: 20_000 });
  await mount.focus();
  await page.keyboard.press("7");
  await expect(viewport.getByRole("button", { name: "Top", exact: true })).toHaveAttribute("aria-pressed", "true");

  const box = (await mount.boundingBox())!;
  const center = { x: box.x + box.width / 2, y: box.y + box.height / 2 };
  const menu = page.getByRole("menu");
  await expect(async () => {
    await page.keyboard.press("Escape");
    await page.mouse.click(center.x - 12, center.y + 12, { button: "right" });
    await expect(menu.getByRole("menuitem", { name: "Copy coordinates" })).toBeVisible({ timeout: 1_000 });
  }).toPass({ timeout: 15_000 });
  await expect(menu.getByRole("menuitemcheckbox", { name: "Grid" })).toHaveAttribute("aria-checked", "true");
  await expect(menu.getByRole("menuitem", { name: "Add pin" })).toHaveCount(0);
  await menu.getByRole("menuitem", { name: "Copy coordinates" }).click();
  await expect.poll(() => page.evaluate(() => navigator.clipboard.readText())).toMatch(/^(-?\d+\.\d+, ){2}-?\d+\.\d+ mm$/);

  await page.mouse.click(center.x, center.y, { button: "right" });
  await menu.getByRole("menuitemcheckbox", { name: "Wireframe" }).click();
  await expect(viewport.getByRole("button", { name: "Wire", exact: true })).toHaveAttribute("aria-pressed", "true");
  await page.mouse.click(center.x, center.y, { button: "right" });
  await menu.getByRole("menuitem", { name: "Reset view" }).click();
  await expect(viewport.getByRole("button", { name: "Iso", exact: true })).toHaveAttribute("aria-pressed", "true");

  await page.mouse.move(center.x, center.y);
  await page.mouse.down({ button: "right" });
  await page.mouse.move(center.x + 80, center.y + 30, { steps: 4 });
  await page.mouse.up({ button: "right" });
  await expect(menu).toHaveCount(0);
});

async function blueExtents(canvas: Locator): Promise<[number, number][]> {
  const screenshot = (await canvas.screenshot()).toString("base64");
  return canvas.evaluate(async (_element, encoded) => {
    const raw = Uint8Array.from(atob(encoded), (character) => character.charCodeAt(0));
    const bitmap = await createImageBitmap(new Blob([raw], { type: "image/png" }));
    const { width, height } = bitmap;
    const context = new OffscreenCanvas(width, height).getContext("2d")!;
    context.drawImage(bitmap, 0, 0);
    bitmap.close();
    const pixels = context.getImageData(0, 0, width, height).data;
    const half = Math.floor(width / 2);
    return [0, half].map((start): [number, number] => {
      let [left, right] = [half, 0];
      for (let y = 0; y < height; y++) {
        for (let x = 0; x < half; x++) {
          const at = (y * width + start + x) * 4;
          if (pixels[at + 2] < 80 + Math.max(pixels[at], pixels[at + 1])) continue;
          left = Math.min(left, x);
          right = Math.max(right, x);
        }
      }
      return [left / half, right / half];
    });
  }, screenshot);
}

for (const opening of ["side", "onion"]) {
  test(`side by side fits both models after opening in ${opening} mode`, async ({ page }) => {
    await page.setViewportSize({ width: 1440, height: 900 });
    await serveLive(page, (route, query) =>
      binary(route, BLUE_SHEET, ["main", MAIN_PIN].includes(query.get("rev")!) ? MAIN_PIN : TOPIC_PIN));
    await page.goto(`/wing/compare/main...topic?view=models&mode=${opening}`);

    const viewport = page.locator(".mc-viewport");
    const canvas = viewport.locator("canvas");
    await expect(viewport.locator(".mc-footer-meta")).toContainText("Head 2 / 2", { timeout: 20_000 });
    await page.addStyleTag({ content: ".mc-hud { opacity: 0 !important; }" });
    const side = viewport.getByRole("button", { name: "Side by side", exact: true });
    if (opening !== "side") await side.click();
    await expect(side).toHaveAttribute("aria-pressed", "true");

    let opened: [number, number][] = [];
    await expect(async () => {
      opened = await blueExtents(canvas);
      for (const [left, right] of opened) {
        expect(left).toBeGreaterThan(0.02);
        expect(right).toBeLessThan(0.98);
        expect(right - left).toBeGreaterThan(0.6);
      }
    }).toPass({ timeout: 20_000 });

    await viewport.getByRole("button", { name: "Iso", exact: true }).click();
    await expect(async () => {
      const reset = await blueExtents(canvas);
      reset.flat().forEach((edge, index) => expect(Math.abs(edge - opened.flat()[index])).toBeLessThan(0.01));
    }).toPass({ timeout: 10_000 });
  });
}

test("a failed refinement keeps both compared models and can be retried", async ({ page }) => {
  let failing = true;
  const { requests } = await serveLive(page, (route, query) =>
    failing && tierOf(query) !== "50000"
      ? route.fulfill({ status: 503, json: { detail: "Preview worker is busy." } })
      : binary(route, tierMesh(query), ["main", MAIN_PIN].includes(query.get("rev")!) ? MAIN_PIN : TOPIC_PIN));
  await page.goto("/wing/compare/main...topic?view=models");

  const viewport = page.locator(".mc-viewport");
  await expect(viewport.getByText("Could not load more detail: Preview worker is busy.")).toBeVisible({ timeout: 20_000 });
  await expect(viewport.locator("canvas")).toBeVisible({ timeout: 20_000 });
  await expect(viewport.locator(".mc-footer-meta")).toContainText(`Head 20 / ${ORIGINAL.toLocaleString("en-US")}`);
  await expect(viewport.getByRole("group", { name: "Surface color" })).toBeVisible();
  await viewport.getByRole("button", { name: "Onion skin", exact: true }).click();
  await expect(viewport.getByRole("group", { name: "Surface color" })).toHaveCount(0);

  failing = false;
  await viewport.getByRole("button", { name: "Retry" }).click();
  await expect(viewport.locator(".mc-footer-meta")).toContainText(`Head ${ORIGINAL.toLocaleString("en-US")} / ${ORIGINAL.toLocaleString("en-US")}`, { timeout: 30_000 });
  await expect(viewport.locator(".mc-footer-meta")).toContainText(`Base ${ORIGINAL.toLocaleString("en-US")} / ${ORIGINAL.toLocaleString("en-US")}`);
  expect(new Set(requests.filter((query) => tierOf(query) !== "50000").map((query) => query.get("rev"))))
    .toEqual(new Set([MAIN_PIN, TOPIC_PIN]));
});
