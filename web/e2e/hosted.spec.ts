import { expect, test, type Page } from "@playwright/test";
import { selectView } from "./workspace";

const server = process.env.TALOS_E2E_URL;
const password = process.env.TALOS_E2E_PASSWORD || "workbench smoke pass";
test.skip(!server, "Hosted server fixture is disabled.");

async function signIn(page: Page) {
  await page.goto(server!);
  await page.getByLabel("Username", { exact: true }).fill("smoke-admin");
  await page.getByLabel("Password", { exact: true }).fill(password);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByLabel("Project", { exact: true })).toHaveValue("workbench-demo");
}

async function openWing(page: Page) {
  await page.getByRole("button", { name: "Files", exact: true }).click();
  await page.locator(".file-tree summary").getByText("params", { exact: true }).click();
  await page.getByRole("button", { name: "wing.yaml", exact: true }).click();
  await expect(page.locator(".cm-editor")).toBeVisible();
}

test("M3: snapshot files have shareable URLs and tabs survive reload", async ({ page }) => {
  await signIn(page);
  await openWing(page);
  await expect(page).toHaveURL(/wing\.yaml/);
  await page.reload();
  await expect(page.locator(".cm-editor")).toBeVisible();
  await page.getByRole("button", { name: "Files", exact: true }).click();
  await page.locator(".file-tree summary").getByText("build", { exact: true }).click();
  await page.getByRole("button", { name: "lap_traces.parquet", exact: true }).click();
  await expect(page.getByText("Showing 200 rows (up to 200)")).toBeVisible();
  await page.getByRole("group", { name: "Panel placement" }).getByRole("button", { name: "Dock right", exact: true }).click();
  await expect(page.locator(".workbench-panel:visible")).toHaveCount(2);
  await page.reload();
  await expect(page.locator(".workbench-panel:visible")).toHaveCount(2);
});

test("M4: administrators sign in and inspect usage", async ({ page }) => {
  await signIn(page);
  await selectView(page, "Account");
  await expect(page.getByRole("heading", { name: "ATR usage and quotas" })).toBeVisible();
  await page.getByRole("button", { name: "Sign out", exact: true }).click();
  await expect(page.getByRole("button", { name: "Sign in" })).toBeVisible();
});

test("M5 and M6: branch, edit AoA, stream a run, compare, and merge", async ({ page }) => {
  test.setTimeout(120_000);
  await signIn(page);
  const feature = `smoke-${Date.now()}`;
  await page.getByLabel("Base revision").selectOption("main");
  await page.getByLabel("Head revision").selectOption("main");
  await selectView(page, "Branches");
  await page.getByLabel("Branch name").fill(feature);
  await page.getByRole("button", { name: "Create from head" }).click();
  await expect(page.getByLabel("Head revision")).toHaveValue(feature);
  await openWing(page);
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  const editor = page.locator(".cm-content");
  const original = await editor.innerText();
  const source = original.replace(/(^flap:\n(?:[ \t]+[^\n]*\n)*?[ \t]+aoa_deg: )([-.\d]+)/m,
    (_value, key: string, angle: string) => `${key}${Number(angle) + (Number(angle) < 20 ? 2 : -2)}`);
  expect(source).not.toBe(original);
  await editor.fill(source);
  await page.getByLabel("Commit message", { exact: true }).fill("Workbench flap angle");
  await page.getByRole("button", { name: "Commit", exact: true }).click();
  await expect(page.getByText(/Committed as/)).toBeVisible();

  await selectView(page, "Simulation DAG");
  await page.getByLabel("Commit run outputs").check();
  await page.getByRole("button", { name: "Run fast pipeline" }).click();
  await expect(page.getByText("Pipeline run completed")).toBeVisible({ timeout: 30_000 });
  await expect(page.locator('[data-run-state="computed"], [data-run-state="cache_hit"]').first()).toBeVisible();

  await selectView(page, "Diff & Review");
  await expect(page.getByLabel("Head revision")).toHaveValue(feature);
  await expect(page.getByText("flap.aoa_deg", { exact: true })).toBeVisible({ timeout: 30_000 });
  await selectView(page, "Branches");
  await page.getByLabel("Target branch").selectOption("main");
  await page.getByLabel("Source branch").selectOption(feature);
  await page.getByRole("button", { name: "Merge", exact: true }).click();
  await expect(page.getByText(/Merge: fast forward/)).toBeVisible();
});
