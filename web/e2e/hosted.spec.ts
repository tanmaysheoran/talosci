import { expect, test, type Page } from "@playwright/test";
import { installedPlugins, selectRepoTab } from "./workspace";

const server = process.env.TALOS_E2E_URL;
const password = process.env.TALOS_E2E_PASSWORD || "workbench smoke pass";
test.skip(!server, "Hosted server fixture is disabled.");

async function signIn(page: Page) {
  await page.goto(server!);
  await page.getByLabel("Username", { exact: true }).fill("smoke-admin");
  await page.getByLabel("Password", { exact: true }).fill(password);
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("button", { name: "Sign out", exact: true })).toBeVisible();
}

async function requireStarter(page: Page) {
  const { ids } = await installedPlugins(page.request, `${server}/api/plugins`);
  test.skip(!ids.has("motorsport") || !ids.has("lapsim"), "Needs the motorsport and lapsim plugins.");
  await expect(page.getByRole("link", { name: "workbench-demo" })).toBeVisible();
}

async function createProject(page: Page) {
  const name = `hosted-${Date.now()}`;
  await page.goto(`${server}/new`);
  await page.getByLabel("Project name").fill(name);
  await page.getByLabel("Template").selectOption("");
  await page.getByRole("button", { name: "Create project" }).click();
  await expect(page).toHaveURL(new RegExp(`/${name}$`));
  return name;
}

test("signing in discovers plugins and a plain project supports commits and storage GC", async ({ page }) => {
  const registry: number[] = [];
  page.on("response", (response) => {
    if (response.url().endsWith("/api/plugins")) registry.push(response.status());
  });
  await signIn(page);
  await expect.poll(() => registry).toEqual([200]);

  const project = await createProject(page);
  await page.getByRole("button", { name: "Create a file" }).click();
  const dialog = page.getByRole("dialog", { name: "Create new file" });
  await dialog.getByLabel("File path").fill("params/setup.yaml");
  await dialog.getByLabel("Contents").fill("mass_kg: 240\n");
  await dialog.getByLabel("Commit message").fill("Add setup");
  await dialog.getByRole("button", { name: "Commit file" }).click();
  await expect(page.locator(".cm-editor")).toBeVisible();
  await page.reload();
  await expect(page.locator(".cm-editor")).toBeVisible();

  await page.goto(`${server}/${project}/settings`);
  await page.getByRole("button", { name: "Run CAS GC" }).click();
  await expect(page.locator(".form-notice")).toContainText(/GC reclaimed/i);
});

test.describe("away from UTC", () => {
  test.use({ timezoneId: "Asia/Kolkata" });

  test("commit dates follow the chosen clock and filter from midnight UTC", async ({ page }) => {
    await signIn(page);
    const project = await createProject(page);
    await page.getByRole("button", { name: "Create a file" }).click();
    const dialog = page.getByRole("dialog", { name: "Create new file" });
    await dialog.getByLabel("File path").fill("notes.txt");
    await dialog.getByLabel("Commit message").fill("Add notes");
    const share = dialog.getByLabel("Record my UTC offset (+05:30)");
    await expect(share).toBeChecked();
    await dialog.getByRole("button", { name: "Commit file" }).click();
    await expect(page.locator(".cm-editor")).toBeVisible();

    await page.goto(`${server}/${project}/commits`);
    const row = page.getByRole("row").filter({ hasText: "Add notes" });
    await expect(row.locator("time")).toHaveText(/ \+05:30$/);
    await page.getByLabel("Times").selectOption("utc");
    await expect(row.locator("time")).toHaveText(/ \+00:00$/);
    await page.reload();
    await expect(page.getByLabel("Times")).toHaveValue("utc");
    await page.getByLabel("Times").selectOption("author");
    await expect(row.locator("time")).toHaveText(/ \+05:30$/);

    const since = page.getByLabel("Since (UTC date)");
    await since.fill("2999-01-01");
    await expect(page.getByText("No matching snapshots")).toBeVisible();
    await since.fill("2026-01-01");
    await expect(row).toBeVisible();
  });
});

test("nested URLs load cold and survive reload, including YAML and Parquet viewers", async ({ page }) => {
  await signIn(page);
  await requireStarter(page);
  await page.goto(`${server}/workbench-demo/blob/main/params/wing.yaml`);
  await expect(page.locator(".cm-editor")).toBeVisible();
  await page.reload();
  await expect(page.locator(".cm-editor")).toBeVisible();

  await page.goto(`${server}/workbench-demo/blob/main/build/lap_traces.parquet`);
  await expect(page.getByText("Showing 200 rows (up to 200)")).toBeVisible();
});

test("administrators sign in, update profile, inspect account usage, and sign out", async ({ page }) => {
  await signIn(page);
  await page.goto(`${server}/settings`);
  await expect(page.getByRole("heading", { name: "Profile" })).toBeVisible();
  await page.getByLabel("Display name").fill("Smoke Admin");
  await page.getByLabel("Email").fill("smoke@example.com");
  await page.getByRole("button", { name: "Save profile", exact: true }).click();
  await expect(page.getByText("Profile saved.")).toBeVisible();
  await expect(page.getByRole("heading", { name: "ATR usage and quotas" })).toBeVisible();
  await page.getByRole("button", { name: "Sign out", exact: true }).click();
  await expect(page.getByRole("button", { name: "Sign in" })).toBeVisible();
});

test("branch, edit AoA, run in Actions, compare, and merge", async ({ page }) => {
  test.setTimeout(120_000);
  await signIn(page);
  await requireStarter(page);
  await page.getByRole("link", { name: "workbench-demo" }).click();
  await page.getByRole("button", { name: "Clone", exact: true }).click();
  await expect(page.getByRole("dialog", { name: "Clone repository" })).toContainText("talos clone");
  await page.keyboard.press("Escape");
  const feature = `smoke-${Date.now()}`;

  await selectRepoTab(page, "Branches");
  await page.getByLabel("Branch name").fill(feature);
  await page.getByRole("button", { name: "Create from head" }).click();
  await expect(page.getByText(`Created ${feature}.`)).toBeVisible();

  await page.goto(`${server}/workbench-demo/blob/${feature}/params/wing.yaml`);
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  const editor = page.locator(".cm-content");
  const original = await editor.innerText();
  const source = original.replace(
    /(^flap:\n(?:[ \t]+[^\n]*\n)*?[ \t]+aoa_deg: )([-.\d]+)/m,
    (_value, key: string, angle: string) => `${key}${Number(angle) + (Number(angle) < 20 ? 2 : -2)}`,
  );
  expect(source).not.toBe(original);
  await editor.fill(source);
  await page.getByLabel("Commit message", { exact: true }).fill("Workbench flap angle");
  await page.getByRole("button", { name: "Commit", exact: true }).click();
  await expect(page.getByText(/Committed as/)).toBeVisible();

  await selectRepoTab(page, "Actions");
  await page.getByRole("button", { name: "Run workflow" }).first().click();
  const dialog = page.getByRole("dialog", { name: "Run pipeline workflow" });
  const profileBox = await dialog.getByLabel("Profile").boundingBox();
  const targetRevSelect = dialog.getByLabel("Run target revision");
  const revBox = await targetRevSelect.boundingBox();
  expect(profileBox).not.toBeNull();
  expect(revBox).not.toBeNull();
  expect(Math.abs(revBox!.width - profileBox!.width)).toBeLessThanOrEqual(4);
  expect(revBox!.height).toBeGreaterThanOrEqual(30);
  await targetRevSelect.selectOption(feature);
  await dialog.getByLabel("Commit run outputs back to branch").check();
  await dialog.getByRole("button", { name: /^Run / }).click();
  await expect(page.getByText("Pipeline run completed")).toBeVisible({ timeout: 30_000 });

  await page.goto(`${server}/workbench-demo/compare/main...${feature}`);
  await expect(page.locator('.param-row[data-key="flap.aoa_deg"]')).toContainText("Flap · Angle of attack (°)", {
    timeout: 30_000,
  });

  await selectRepoTab(page, "Branches");
  await page.getByLabel("Target branch").selectOption("main");
  await page.getByLabel("Source branch").selectOption(feature);
  await page.getByRole("button", { name: "Merge", exact: true }).click();
  await expect(page.getByText(/Merge: fast forward/)).toBeVisible();
});

test("admin can run storage GC and confirmed immediate prune from settings", async ({ page }) => {
  await signIn(page);
  await requireStarter(page);
  await page.goto(`${server}/workbench-demo/settings`);
  await expect(page.getByRole("heading", { name: "Storage & Garbage Collection" })).toBeVisible();
  await page.getByRole("button", { name: "Run CAS GC" }).click();
  await expect(page.locator(".form-notice")).toContainText(/GC reclaimed/i);
  await page.getByRole("button", { name: "Prune now" }).click();
  const confirmDialog = page.getByRole("dialog");
  await expect(confirmDialog).toBeVisible();
  await confirmDialog.getByRole("button", { name: /Prune|Confirm|Delete/i }).click();
  await expect(page.locator(".form-notice")).toContainText(/GC reclaimed/i);
});

test("admin can set and inherit the mesh GPU backend independently of GPU use", async ({ page }) => {
  await signIn(page);
  const project = await createProject(page);
  await page.goto(`${server}/${project}/settings`);

  const hardware = page.getByRole("combobox", { name: "Hardware for adding and restoring meshes" });
  const backend = page.getByRole("combobox", { name: "GPU backend", exact: true });
  const save = page.getByRole("button", { name: "Save mesh settings" });
  await expect(backend).toHaveValue("inherit");
  await expect(backend.locator('option[value="inherit"]')).toHaveText(/Machine default \((CUDA|Vulkan)\)/);
  await hardware.selectOption("false");
  await backend.selectOption({ label: "Vulkan" });
  await save.click();
  await expect(page.getByText("Mesh settings saved.")).toBeVisible();

  await page.reload();
  await expect(hardware).toHaveValue("false");
  await expect(backend).toHaveValue("vulkan");
  await backend.selectOption("inherit");
  await save.click();
  await expect(page.getByText("Mesh settings saved.")).toBeVisible();

  await page.reload();
  await expect(backend).toHaveValue("inherit");
  await expect(hardware).toHaveValue("false");
});
