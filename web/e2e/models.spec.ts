import { expect, test, type Page } from "@playwright/test";
import { encodePreview, sheetMesh } from "../src/core/previewFixture";
import { BASE_SHA, HEAD_SHA, mockRepoRoutes, PRIMARY_MESH, reviewDiff } from "./reviewFixtures";
import { selectCompareMode } from "./workspace";

test.use({
  launchOptions: { args: ["--enable-unsafe-swiftshader"] },
  reducedMotion: "reduce",
});

async function serveModels(page: Page, meshPaths: string[]) {
  const baseMesh = encodePreview(sheetMesh(16, 16, [0.2, 0.4, 0.9]));
  const headMesh = encodePreview(sheetMesh(20, 20, [0.9, 0.3, 0.2]));
  await mockRepoRoutes(page, {
    diff: reviewDiff(meshPaths),
    handleOperation: async (route, url, operation) => {
      if (operation !== "mesh/preview") return false;
      const rev = url.searchParams.get("rev") ?? HEAD_SHA;
      const isBase = rev === "main" || rev === BASE_SHA;
      await route.fulfill({
        contentType: "application/octet-stream",
        headers: { "X-Talos-Snapshot": isBase ? BASE_SHA : HEAD_SHA },
        body: Buffer.from(isBase ? baseMesh : headMesh),
      });
      return true;
    },
  });
}

test("Models tab renders 3D diff modes, controls, camera presets, and fits narrow viewport", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await serveModels(page, [PRIMARY_MESH]);
  await page.goto("/wing/compare/main...topic?view=models");
  await expect(page).toHaveURL(/view=models/);

  const viewport = page.locator(".mc-viewport");
  await expect(viewport.locator("canvas")).toBeVisible();
  await expect(viewport).not.toContainText("WebGL error:");

  const sideBtn = viewport.getByRole("button", { name: "Side by side", exact: true });
  const swipeBtn = viewport.getByRole("button", { name: "Swipe", exact: true });
  const onionBtn = viewport.getByRole("button", { name: "Onion skin", exact: true });
  const diffBtn = viewport.getByRole("button", { name: "Difference", exact: true });

  await expect(sideBtn).toHaveAttribute("aria-pressed", "true");

  await swipeBtn.click();
  await expect(swipeBtn).toHaveAttribute("aria-pressed", "true");
  await expect(page).toHaveURL(/mode=swipe/);

  const slider = viewport.getByRole("slider", { name: "Swipe position" });
  await expect(slider).toBeVisible();
  const initialVal = Number(await slider.getAttribute("aria-valuenow"));
  await slider.focus();
  await page.keyboard.press("ArrowRight");
  await expect
    .poll(async () => Number(await slider.getAttribute("aria-valuenow")))
    .toBeGreaterThan(initialVal);

  await onionBtn.click();
  await expect(onionBtn).toHaveAttribute("aria-pressed", "true");
  await expect(page).toHaveURL(/mode=onion/);
  const rangeInput = viewport.getByLabel("Base to Head blend");
  await expect(rangeInput).toBeVisible();
  await rangeInput.fill("75");
  await expect(rangeInput).toHaveValue("75");

  await diffBtn.click();
  await expect(diffBtn).toHaveAttribute("aria-pressed", "true");
  await expect(page).toHaveURL(/mode=diff/);
  await expect(viewport.locator(".cad-legend")).toBeVisible();

  const frontBtn = viewport.getByRole("button", { name: "Front", exact: true });
  await frontBtn.click();
  await expect(frontBtn).toHaveAttribute("aria-pressed", "true");

  await viewport.locator("canvas").click({ button: "right", position: { x: 30, y: 200 } });
  const menu = page.getByRole("menu");
  await expect(menu.getByRole("menuitemcheckbox", { name: "Grid" })).toHaveAttribute("aria-checked", "true");
  await menu.getByRole("menuitem", { name: "Top" }).click();
  await expect(viewport.getByRole("button", { name: "Top", exact: true })).toHaveAttribute("aria-pressed", "true");
  await viewport.getByRole("button", { name: "View menu" }).click();
  await menu.getByRole("menuitem", { name: "Reset view" }).click();
  await expect(viewport.getByRole("button", { name: "Iso", exact: true })).toHaveAttribute("aria-pressed", "true");

  await page.setViewportSize({ width: 390, height: 844 });
  await expect
    .poll(() => page.evaluate(() => document.documentElement.scrollWidth))
    .toBeLessThanOrEqual(390);
});

test("Models tab switches multiple meshes and links from Review Compare models button", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const alternate = "build/second-wing.stl";
  await serveModels(page, [PRIMARY_MESH, alternate]);

  await page.goto("/wing/compare/main...topic");
  await selectCompareMode(page, "Review");

  await page.getByRole("button", { name: "Compare models", exact: true }).click();
  await expect(page).toHaveURL(/view=models/);

  const sidebar = page.getByRole("complementary", { name: "Changed meshes" });
  const items = sidebar.locator(".model-compare-mesh-item");
  await expect(items).toHaveCount(2);
  await items.nth(1).click();
  await expect(page).toHaveURL(/mesh=build%2Fsecond-wing\.stl/);
});
