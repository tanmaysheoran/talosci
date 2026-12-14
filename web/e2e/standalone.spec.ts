import { randomUUID } from "node:crypto";
import { expect, test, type Page } from "@playwright/test";
import { selectView, workspaceTabs } from "./workspace";

const server = process.env.TALOS_STANDALONE_E2E_URL;
test.skip(!server, "Standalone server fixture is disabled.");

async function createProject(page: Page, starter = "") {
  const name = `workbench-${randomUUID().slice(0, 8)}`;
  await page.getByRole("button", { name: "New project" }).click();
  await expect(page.getByLabel("Project name")).toBeFocused();
  await page.getByLabel("Project name").fill(name);
  await page.getByLabel("Starter").selectOption(starter);
  await page.getByLabel("Project name").press("Enter");
  await expect(page.getByLabel("Project", { exact: true })).toHaveValue(name);
  return name;
}

test("standalone opens without accounts, browses an unborn branch, and commits its first file", async ({ page }) => {
  const sessionRequests: string[] = [];
  page.on("request", (request) => {
    if (new URL(request.url()).pathname === "/api/session") sessionRequests.push(request.method());
  });
  await page.goto(`${server}/#tab=%22account%22&active=account`);
  const newProject = page.getByRole("button", { name: "New project" });
  await expect(newProject).toBeVisible();
  for (const label of ["Account", "Sign in", "Sign out"]) {
    await expect(page.getByRole("button", { name: label, exact: true })).toHaveCount(0);
  }
  expect(sessionRequests).toEqual(["GET"]);
  await expect(workspaceTabs(page).getByRole("button", { name: "Account", exact: true })).toHaveCount(0);
  await newProject.click();
  await page.getByLabel("Project name").press("Escape");
  await expect(page.getByLabel("Project name")).toHaveCount(0);
  await expect(newProject).toBeFocused();
  await createProject(page);
  await expect(page.getByLabel("Base revision")).toBeDisabled();
  await expect(page.getByLabel("Head revision")).toBeDisabled();
  await page.getByRole("button", { name: "Open Files", exact: true }).click();
  const sidebar = page.getByRole("complementary", { name: "Project tools" });
  const browse = sidebar.getByLabel("Browse revision");
  const treeResponse = (rev: string) => page.waitForResponse((response) => {
    const url = new URL(response.url());
    return url.pathname.endsWith("/tree") && url.searchParams.get("rev") === rev;
  });
  await expect(sidebar.getByText("This project has no commits yet.")).toBeVisible();
  const defaultBrowse = treeResponse("HEAD");
  await sidebar.getByRole("button", { name: "Browse" }).click();
  expect((await defaultBrowse).status()).toBe(200);
  await browse.fill("main");
  for (let attempt = 0; attempt < 2; attempt += 1) {
    const sameRef = treeResponse("main");
    await browse.press("Enter");
    expect(await (await sameRef).json()).toEqual({ rev: null, entries: [] });
  }
  await browse.fill("does-not-exist");
  await browse.press("Enter");
  await expect(sidebar.getByRole("alert")).toContainText(/ref not found/i);
  await browse.clear();
  await browse.press("Enter");
  await sidebar.getByRole("button", { name: "Add file" }).click();
  await sidebar.getByLabel("File path").fill("docs/notes.md");
  await sidebar.getByLabel("File contents").fill("# First snapshot\n\nWorkbench notes.\n");
  await sidebar.getByLabel("Commit message").fill("Add first project file");
  const commit = page.waitForRequest((request) => request.url().endsWith("/commits") && request.method() === "POST");
  await sidebar.getByLabel("Commit message").press("Enter");
  expect((await commit).postDataJSON()).toMatchObject({ branch: "main", parent: null, changes: [{ path: "docs/notes.md" }] });
  await expect(page.getByRole("heading", { name: "First snapshot" })).toBeVisible();
  await expect(page.getByLabel("Head revision")).toHaveValue("main");
  await expect(page).toHaveURL(/docs%2Fnotes\.md/);
  await page.reload();
  await expect(page.getByRole("heading", { name: "First snapshot" })).toBeVisible();
  await expect(page.getByRole("button", { name: "Account", exact: true })).toHaveCount(0);
});

test("standalone starter supports branch, edit, selected-revision run, review, merge, and delete", async ({ page }) => {
  test.setTimeout(120_000);
  await page.goto(server!);
  const project = await createProject(page, "fsae-rear-wing");
  await expect(page.getByLabel("Head revision")).toHaveValue("main");
  await selectView(page, "Branches");
  await page.getByLabel("Branch name").fill("angle-test");
  await page.getByLabel("Branch name").press("Enter");
  await expect(page.getByText("Created angle-test.")).toBeVisible();
  await expect(page.getByLabel("Head revision")).toHaveValue("angle-test");
  const sidebar = page.getByRole("complementary", { name: "Project tools" });
  await sidebar.getByRole("button", { name: "Files", exact: true }).click();
  await sidebar.locator("summary").getByText("params", { exact: true }).click();
  await sidebar.getByRole("button", { name: "wing.yaml", exact: true }).click();
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  const editor = page.locator(".cm-content");
  const original = await editor.innerText();
  const source = original.replace(/(^flap:\n(?:[ \t]+[^\n]*\n)*?[ \t]+aoa_deg: )([-.\d]+)/m,
    (_value, key: string, angle: string) => `${key}${Number(angle) + 1}`);
  expect(source).not.toBe(original);
  await editor.fill(source);
  await expect(page.getByLabel("Commit branch")).toHaveValue("angle-test");
  await page.getByLabel("Commit message", { exact: true }).fill("Change flap angle");
  await page.getByRole("button", { name: "Commit", exact: true }).click();
  await expect(page.getByText(/Committed as/)).toBeVisible();
  await page.getByRole("button", { name: "Open committed file" }).click();
  await expect(page.locator(".workbench-panel:visible .cm-content")).toContainText(source.split("\n").findLast((line) => line.includes("aoa_deg"))!.trim());

  await sidebar.getByRole("button", { name: "Changes" }).click();
  await expect(sidebar.getByRole("button", { name: /params\/wing\.yaml/ })).toBeVisible();
  await selectView(page, "Simulation DAG");
  await page.getByLabel("Commit run outputs").check();
  const run = page.waitForRequest((request) => request.url().endsWith(`/api/repos/${project}/runs`) && request.method() === "POST");
  await page.getByRole("button", { name: "Run fast pipeline" }).click();
  expect((await run).postDataJSON()).toEqual({ profile: "fast", rev: "angle-test", commit_message: "Run fast pipeline" });
  await expect(page.getByText("Pipeline run completed", { exact: true })).toBeVisible({ timeout: 30_000 });
  await expect(page.locator('[data-run-state="computed"]').first()).toBeVisible();

  await selectView(page, "Diff & Review");
  await expect(page.getByText("flap.aoa_deg", { exact: true })).toBeVisible();
  const originalBase = await page.getByLabel("Base revision").inputValue();
  await page.getByRole("button", { name: "Swap base and head" }).click();
  await expect(page.getByLabel("Base revision")).toHaveValue("angle-test");
  await expect(page.getByLabel("Head revision")).toHaveValue(originalBase);
  await page.getByRole("button", { name: "Swap base and head" }).click();
  await selectView(page, "Branches");
  await page.getByLabel("Target branch").selectOption("main");
  await page.getByLabel("Source branch").selectOption("angle-test");
  await page.getByRole("button", { name: "Merge", exact: true }).click();
  await expect(page.getByText(/Merge: fast forward/)).toBeVisible();
  await page.getByLabel("Target branch").selectOption("angle-test");
  page.once("dialog", (dialog) => dialog.accept());
  await page.getByRole("button", { name: "Delete branch", exact: true }).click();
  await expect(page.getByText("Deleted angle-test.")).toBeVisible();
  await expect(page.getByLabel("Head revision")).toHaveValue("main");

  await selectView(page, "Compute & Audit");
  await page.getByRole("button", { name: "Human", exact: true }).click();
  await expect(page.getByRole("button", { name: "Human", exact: true })).toHaveClass(/is-active/);
  const auditRun = page.waitForRequest((request) => request.url().endsWith(`/api/repos/${project}/runs`) && request.method() === "POST");
  await page.getByRole("button", { name: "Run fast pipeline" }).click();
  expect((await auditRun).postDataJSON()).toEqual({ profile: "fast", rev: "main" });
  await expect(page.getByText(/\[done\] Pipeline run completed/)).toBeVisible({ timeout: 30_000 });
  await page.getByLabel("Color theme").selectOption({ label: "Light" });
  await page.reload();
  await expect(page.getByLabel("Color theme").locator("option:checked")).toHaveText("Light");
});

test("workbench chrome keeps navigation and refs reachable and dock controls persist", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(server!);
  await createProject(page, "f1-rear-wing");
  const nav = workspaceTabs(page);
  const project = page.getByLabel("Project", { exact: true });
  const theme = page.getByLabel("Color theme");
  const base = page.getByLabel("Base revision");
  const head = page.getByLabel("Head revision");

  const [projectBox, themeBox, baseBox, headBox] = await Promise.all(
    [project, theme, base, head].map((control) => control.boundingBox()),
  );
  expect(Math.abs(projectBox!.y - themeBox!.y)).toBeLessThan(3);
  expect(Math.abs(baseBox!.y - headBox!.y)).toBeLessThan(2);

  const reportButton = page.getByRole("button", { name: "PR Report" });
  await reportButton.click();
  const report = page.getByRole("dialog", { name: "Review report" });
  await expect(report.getByRole("button", { name: "Close", exact: true })).toBeFocused();
  await report.getByRole("button", { name: "Markdown", exact: true }).click();
  await expect(report.locator("pre")).toContainText("TalosCI");
  await report.getByRole("button", { name: "Copy", exact: true }).click();
  await expect(report.getByRole("status")).toHaveText("Report copied.");
  const download = page.waitForEvent("download");
  await report.getByRole("button", { name: "Download .md" }).click();
  expect((await download).suggestedFilename()).toMatch(/^talos-review-.+\.md$/);
  await page.keyboard.press("Escape");
  await expect(reportButton).toBeFocused();

  const placement = page.getByRole("group", { name: "Panel placement" });
  await selectView(page, "Replay");
  await placement.getByRole("button", { name: "Float panel", exact: true }).click();
  await expect(page.locator(".dv-groupview-floating")).toBeVisible();
  await placement.getByRole("button", { name: "Dock right", exact: true }).click();
  await expect(page.locator(".workbench-panel:visible")).toHaveCount(2);
  const panelTops = await page.locator(".workbench-panel:visible").evaluateAll(
    (panels) => panels.map((panel) => Math.round(panel.getBoundingClientRect().top)),
  );
  const contentTop = Math.round((await page.locator(".workbench-dock").boundingBox())!.y);
  expect(panelTops).toEqual([contentTop, contentTop]);
  await page.reload();
  await expect(page.locator(".workbench-panel:visible")).toHaveCount(2);
  await placement.getByRole("button", { name: "Return to tabs", exact: true }).click();
  await expect(page.locator(".dv-tabs-and-actions-container:visible")).toHaveCount(0);

  await page.setViewportSize({ width: 390, height: 844 });
  const narrowProject = await project.boundingBox();
  const narrowTheme = await theme.boundingBox();
  expect(Math.abs(narrowProject!.y - narrowTheme!.y)).toBeLessThan(3);
  for (const control of [project, theme, base, head, placement.getByRole("button", { name: "Dock below", exact: true })]) {
    const box = await control.boundingBox();
    expect(box!.x).toBeGreaterThanOrEqual(0);
    expect(box!.x + box!.width).toBeLessThanOrEqual(390);
  }
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth)).toBe(390);
  await selectView(page, "Compute & Audit");
  await expect(page.getByText("ATR compute budget", { exact: true })).toBeVisible();
  await page.getByRole("button", { name: "Copy workspace link" }).click();
  await expect(page.getByText("Workspace link copied", { exact: true })).toBeVisible();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(page.url());
  await page.evaluate(() => Object.defineProperty(navigator, "clipboard", { value: undefined }));
  await selectView(page, "Replay");
  await placement.getByRole("button", { name: "Dock below", exact: true }).click();
  await expect(page.locator(".workbench-panel:visible")).toHaveCount(2);
  await placement.getByRole("button", { name: "Return to tabs", exact: true }).click();
  await expect(page.locator(".dv-tabs-and-actions-container:visible")).toHaveCount(0);
  await page.getByRole("button", { name: "Copy workspace link" }).click();
  expect(await page.evaluate(() => {
    const clipboard = Object.getOwnPropertyDescriptor(Navigator.prototype, "clipboard")?.get?.call(navigator) as Clipboard;
    return clipboard.readText();
  })).toBe(page.url());
});

test("open file tabs guard edits and switching to an existing blank project keeps Open Files clickable", async ({ page }) => {
  await page.setViewportSize({ width: 1440, height: 900 });
  await page.goto(server!);
  await page.getByLabel("Color theme").selectOption({ label: "Light" });
  const empty = await createProject(page);
  const populated = await createProject(page, "fsae-rear-wing");
  const nav = workspaceTabs(page);
  const project = page.getByLabel("Project", { exact: true });
  const sidebar = page.getByRole("complementary", { name: "Project tools" });
  await sidebar.getByRole("button", { name: "Files", exact: true }).click();
  await sidebar.locator("summary").getByText("params", { exact: true }).click();
  await sidebar.getByRole("button", { name: "wing.yaml", exact: true }).click();
  const wing = nav.getByRole("button", { name: "wing.yaml", exact: true });
  await expect(wing).toHaveAttribute("aria-pressed", "true");
  await selectView(page, "Diff & Review");
  await expect(wing).toHaveAttribute("aria-pressed", "false");
  await wing.click();
  await expect(wing).toHaveAttribute("aria-pressed", "true");
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  const editor = page.locator(".cm-content");
  await editor.fill(`${await editor.innerText()}\n# unsaved change`);
  await expect(nav.getByLabel("Unsaved changes")).toBeVisible();
  page.once("dialog", (dialog) => dialog.dismiss());
  await nav.getByRole("button", { name: "Close wing.yaml" }).click();
  await expect(wing).toHaveAttribute("aria-pressed", "true");
  await expect(editor).toContainText("unsaved change");

  page.once("dialog", (dialog) => dialog.dismiss());
  await project.selectOption(empty);
  await expect(project).toHaveValue(populated);
  page.once("dialog", (dialog) => dialog.accept());
  await project.selectOption(empty);
  await expect(project).toHaveValue(empty);
  await page.getByRole("button", { name: "Open Files", exact: true }).click();
  await expect(sidebar.getByText("This project has no commits yet.")).toBeVisible();
  await expect(wing).toHaveCount(0);
  await project.selectOption(populated);
  await expect(wing).toHaveAttribute("aria-pressed", "true");
  await expect(nav.getByLabel("Unsaved changes")).toHaveCount(0);
  await expect(page.locator(".dv-tabs-and-actions-container:visible")).toHaveCount(0);
  await wing.click();
  await expect(page.locator(".cm-content")).not.toContainText("unsaved change");
  await nav.getByRole("button", { name: "Close wing.yaml" }).click();
  await expect(wing).toHaveCount(0);
});
