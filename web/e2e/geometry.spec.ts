import { readFileSync } from "node:fs";
import { expect, test } from "@playwright/test";
import type { StaticDemoBundle } from "../src/types";
import { selectCompareMode } from "./workspace";

test.use({ launchOptions: { args: ["--enable-unsafe-swiftshader"] }, reducedMotion: "reduce" });

test("3D review controls remain clickable in a stacked inspector", async ({ page }) => {
  await page.setViewportSize({ width: 1050, height: 850 });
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

  const mesh = page.getByLabel("Mesh file");
  await expect(mesh).toHaveValue(original);
  await mesh.selectOption(alternate);
  await expect(mesh).toHaveValue(alternate);

  const front = page.getByRole("button", { name: "Front", exact: true });
  await expect(front).toBeEnabled();
  await page.locator(".cad-canvas-mount").focus();
  await page.keyboard.press("2");
  await expect(front).toHaveAttribute("aria-pressed", "true");
  const wire = page.getByRole("button", { name: "Wire", exact: true });
  await wire.click();
  await expect(wire).toHaveAttribute("aria-pressed", "true");

  const height = () => page.locator(".cad-viewport").evaluate((el) => el.clientHeight);
  const initial = await height();
  expect(initial).toBeGreaterThan(300);
  await page.getByRole("button", { name: "Expand", exact: true }).click();
  await expect.poll(height).toBeGreaterThan(initial);

  await page.getByRole("button", { name: "PR Report", exact: true }).click();
  const report = page.getByRole("dialog");
  await expect(report).toBeVisible();
  await expect(report.getByRole("button", { name: "Copy", exact: true })).toBeEnabled();
  await page.keyboard.press("Escape");
  await expect(report).toHaveCount(0);
});
