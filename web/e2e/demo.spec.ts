import { expect, test } from "@playwright/test";
import { selectCompareMode, selectRepoTab } from "./workspace";

test("static demo redirects to replay, plays all circuits, and switches repo tabs", async ({ page }) => {
  await page.goto("/");
  await expect(page).toHaveURL(/#\/demo\/compare\/.+\?view=replay/);

  const replay = page.getByRole("region", { name: "Lap replay" });
  await expect(replay).toBeVisible();
  const circuit = replay.getByLabel("Replay circuit");
  const options = await circuit
    .locator("option")
    .evaluateAll((items) => items.map((item) => (item as HTMLOptionElement).value));
  expect(options.length).toBeGreaterThanOrEqual(3);

  for (const option of options) {
    await circuit.selectOption(option);
    await expect(replay.locator('[data-car="base"]')).toBeVisible();
    await expect(replay.locator('[data-car="head"]')).toBeVisible();
    await replay.getByRole("button", { name: "Play", exact: true }).click();
    await expect(replay.getByTestId("replay-clock")).not.toHaveText(/^0\.00 /);
    await replay.getByRole("button", { name: "Pause", exact: true }).click();
  }

  await selectRepoTab(page, "Branches");
  await expect(page).toHaveURL(/#\/demo\/branches/);
  await expect(page.locator(".status-dot")).toHaveCount(0);

  await selectRepoTab(page, "Audit");
  await expect(page).toHaveURL(/#\/demo\/audit/);
  await expect(page.getByText("ATR compute budget", { exact: true })).toBeVisible();
});

test("old-style legacy hash link redirects cleanly in static demo", async ({ page }) => {
  await page.goto("/#repo=demo&active=branches");
  await expect(page).toHaveURL(/#\/demo\/branches/);
  await expect(page.getByText(/Branches \(/)).toBeVisible();
});

test("review mode renders dot-free gates, structured diffs, GFM report, and fits narrow viewport", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await selectCompareMode(page, "Review");

  await expect(page.locator(".status-dot")).toHaveCount(0);
  await expect(page.locator(".gate-summary .gate-status-warn")).toHaveText("Warning");

  const paramsSection = page.locator(".params-section");
  const firstGroupTitle = paramsSection.locator(".param-group-head .param-group-path").first();
  await expect(firstGroupTitle).toHaveText("params/wing.yaml");
  await expect(paramsSection.locator(".param-chart-card").first()).toBeVisible();

  // Expand build/aero_map.json and inspect Drag map (CD grid)
  await paramsSection.locator(".param-group-head", { hasText: "build/aero_map.json" }).click();
  const cdGridRow = paramsSection.locator('.param-row[data-key="cd_grid"]').first();
  await expect(cdGridRow).toContainText("Drag map (CD grid)");
  await expect(cdGridRow).toContainText("3 × 2 grid");
  await cdGridRow.click();
  await expect(paramsSection.locator(".param-detail .value-grid").first()).toBeVisible();
  await expect(paramsSection.locator(".param-detail .grid-profile-svg").first()).toBeVisible();

  // Expand build/aero_polar.json and inspect points record array
  await paramsSection.locator(".param-group-head", { hasText: "build/aero_polar.json" }).click();
  const pointsRow = paramsSection.locator('.param-row[data-key="points"]').first();
  await expect(pointsRow).toContainText("6 records");
  await pointsRow.click();
  await expect(
    paramsSection.locator('.param-detail .value-records th[data-col="ride_height_mm"]').first(),
  ).toHaveText("Ride height (mm)");

  // Close-value pair (surface_area_mm2) displays distinct Base and Head strings
  await paramsSection.locator(".param-group-head", { hasText: "build/geometry_check.json" }).click();
  const areaRow = paramsSection.locator('.param-row[data-key$="surface_area_mm2"]').first();
  const baseText = await areaRow.locator(".param-col-base").innerText();
  const headText = await areaRow.locator(".param-col-head").innerText();
  expect(baseText).not.toBe(headText);

  await expect(paramsSection).not.toContainText("[object Object]");

  // Filter keys by substring (matches both raw key and humanized label)
  const filterInput = paramsSection.getByLabel("Filter parameter keys");
  await filterInput.fill("aoa");
  await expect(paramsSection.locator(".param-row")).toHaveCount(1);
  await filterInput.fill("");

  await page.getByRole("tab", { name: /Gates/ }).click();
  await expect(page.locator(".gate-row .gate-status-pass").first()).toHaveText("Passed");
  await expect(page.locator(".gate-row .gate-severity").first()).toHaveText(/Blocking|Advisory/);

  // Narrow viewport has zero horizontal overflow on Review
  await page.setViewportSize({ width: 390, height: 844 });
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
  await page.setViewportSize({ width: 1440, height: 900 });

  // Report page section inside Compare (?view=report)
  await selectCompareMode(page, "Report");
  await expect(page).toHaveURL(/view=report/);
  await expect(page.locator(".md-table").first()).toBeVisible();
  await expect(page.locator(".md-table td .gate-status-pass").first()).toHaveText("Passed");
  await page.getByRole("button", { name: "FSAE brief", exact: true }).click();
  await expect(page.locator(".contains-task-list input[type='checkbox']")).toHaveCount(4);

  // Narrow viewport has zero horizontal overflow on Report
  await page.setViewportSize({ width: 390, height: 844 });
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});
