import { readFileSync } from "node:fs";
import { expect, test } from "@playwright/test";
import type { StaticDemoBundle } from "../src/types";
import { selectCompareMode } from "./workspace";

test.use({
  launchOptions: { args: ["--enable-unsafe-swiftshader"] },
  reducedMotion: "reduce",
});

test("Models tab renders 3D diff modes, controls, camera presets, and fits narrow viewport", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await selectCompareMode(page, "Models");
  await expect(page).toHaveURL(/view=models/);

  const viewport = page.locator(".mc-viewport");
  await expect(viewport.locator("canvas")).toBeVisible();
  await expect(viewport).not.toContainText("WebGL error:");

  // Mode buttons toggle aria-pressed and URL mode= param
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

  // Narrow viewport has zero horizontal overflow
  await page.setViewportSize({ width: 390, height: 844 });
  await expect
    .poll(() => page.evaluate(() => document.documentElement.scrollWidth))
    .toBeLessThanOrEqual(390);
});

test("Models tab switches multiple meshes and links from Review Compare models button", async ({
  page,
}) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  const bundle: StaticDemoBundle = JSON.parse(
    readFileSync(new URL("../public/demo-data.json", import.meta.url), "utf8"),
  );
  const original = bundle.diff.mesh_paths[0];
  const alternate = "build/second-wing.stl";
  bundle.meshes[alternate] = bundle.meshes[original];
  bundle.diff.mesh_paths.push(alternate);
  await page.route("**/demo-data.json", (route) => route.fulfill({ json: bundle }));

  await page.goto("/");
  await selectCompareMode(page, "Review");

  await page.getByRole("button", { name: "Compare models", exact: true }).click();
  await expect(page).toHaveURL(/view=models/);

  const sidebar = page.getByRole("complementary", { name: "Changed meshes" });
  const items = sidebar.locator(".model-compare-mesh-item");
  await expect(items).toHaveCount(2);
  await items.nth(1).click();
  await expect(page).toHaveURL(/mesh=build%2Fsecond-wing\.stl/);
});
