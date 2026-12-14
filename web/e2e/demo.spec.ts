import { expect, test } from "@playwright/test";
import { selectView, workspaceTabs } from "./workspace";

test("M1: the exported standalone bundle still opens the review tabs", async ({ page }) => {
  await page.goto("/");
  const nav = workspaceTabs(page);
  await expect(page.getByLabel("Open view")).toHaveCount(0);
  await expect(nav.getByRole("button", { name: "Close Branches" })).toHaveCount(0);

  await selectView(page, "Simulation DAG");
  await expect(page.getByText("Simulation pipeline", { exact: true })).toBeVisible();
  await selectView(page, "Branches");
  await expect(page).toHaveURL(/active=branches/);
  await expect(page.locator(".status-dot")).toHaveCount(0);
});

test("M2 and M7: the demo opens on replay and all exported circuits are playable", async ({ page }) => {
  await page.goto("/");
  const replay = page.getByRole("region", { name: "Lap replay" });
  await expect(replay).toBeVisible();
  const circuit = replay.getByLabel("Replay circuit");
  const options = await circuit.locator("option").evaluateAll((items) => items.map((item) => (item as HTMLOptionElement).value));
  expect(options.length).toBeGreaterThanOrEqual(3);
  for (const option of options) {
    await circuit.selectOption(option);
    await expect(replay.locator('[data-car="base"]')).toBeVisible();
    await expect(replay.locator('[data-car="head"]')).toBeVisible();
    await replay.getByRole("button", { name: "Play", exact: true }).click();
    await expect(replay.getByTestId("replay-clock")).not.toHaveText(/^0\.00 /);
    await replay.getByRole("button", { name: "Pause", exact: true }).click();
  }
});

test("UI overhaul: dot-free gates, structured cd_grid diffs, GFM reports, and floating/docked tools", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto("/");
  await selectView(page, "Diff & Review");

  // No decorative status dots anywhere; gate status reads clean lowercase pass/warn
  await expect(page.locator(".status-dot")).toHaveCount(0);
  await expect(page.locator(".gate-summary .gate-status-warn")).toHaveText("warn");

  // Source parameters (params/wing.yaml) come before build/ outputs; cd_grid is collapsed as 3 x 2 grid
  const firstGroupTitle = page.locator(".param-group-head span").first();
  await expect(firstGroupTitle).toHaveText("params/wing.yaml");

  const cdGridSummary = page.locator(".param-structured-summary", { hasText: "cd_grid" }).first();
  await expect(cdGridSummary).toContainText("3 × 2 grid");
  await cdGridSummary.click();
  await expect(page.locator(".param-structured .value-grid").first()).toBeVisible();

  const pointsSummary = page.locator(".param-structured-summary", { hasText: "points" }).first();
  await expect(pointsSummary).toContainText("6 records");
  await pointsSummary.click();
  await expect(page.locator(".param-structured .value-records th", { hasText: "ride_height_mm" }).first()).toBeVisible();
  await expect(page.locator(".inspector-rail")).not.toContainText("[object Object]");

  await page.getByRole("tab", { name: /Gates/ }).click();
  await expect(page.locator(".gate-row .gate-status-pass").first()).toHaveText("pass");

  // Rendered PR Report + FSAE Brief use GFM tables, checkboxes, and structured ParameterValue for cd_grid & points
  await page.getByRole("button", { name: "PR Report", exact: true }).click();
  const dialog = page.getByRole("dialog", { name: "Review report" });
  await expect(dialog.locator(".md-table").first()).toBeVisible();
  await expect(dialog.locator(".md-table td .gate-status-pass").first()).toHaveText("pass");
  await expect(dialog.locator(".md-table .parameter-value summary", { hasText: "3 × 2 grid" }).first()).toBeVisible();
  await expect(dialog.locator(".md-table .parameter-value summary", { hasText: "6 records" }).first()).toBeVisible();

  await dialog.getByRole("button", { name: "FSAE brief", exact: true }).click();
  await expect(dialog.locator(".contains-task-list input[type='checkbox']")).toHaveCount(4);

  // Float the report window over Diff & Review, then dock it right via its header and close it
  await dialog.getByRole("button", { name: "Float window", exact: true }).click();
  await expect(dialog).toHaveCount(0);
  const floating = page.locator(".dv-groupview-floating");
  await expect(floating).toBeVisible();
  await expect(page.locator(".dv-render-overlay-float .report-panel .md-table").first()).toBeVisible();

  await floating.getByRole("button", { name: "Dock right", exact: true }).click();
  await expect(page.locator(".workbench-panel:visible")).toHaveCount(2);

  const placement = page.getByRole("group", { name: "Panel placement" });
  await placement.getByRole("button", { name: "Return to tabs", exact: true }).click();
  await expect(page.locator(".dv-tabs-and-actions-container:visible")).toHaveCount(0);
  await workspaceTabs(page).getByRole("button", { name: "Close Review report", exact: true }).click();
  await expect(workspaceTabs(page).getByRole("button", { name: "Review report", exact: true })).toHaveCount(0);

  // Float Replay over Diff & Review, dock right, and return to tabs
  await selectView(page, "Replay");
  await placement.getByRole("button", { name: "Float panel", exact: true }).click();
  await expect(floating).toBeVisible();
  await placement.getByRole("button", { name: "Dock right", exact: true }).click();
  await expect(page.locator(".workbench-panel:visible")).toHaveCount(2);
  await placement.getByRole("button", { name: "Return to tabs", exact: true }).click();
  await expect(page.locator(".dv-tabs-and-actions-container:visible")).toHaveCount(0);
});
