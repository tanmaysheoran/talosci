import { randomUUID } from "node:crypto";
import { expect, test, type Page } from "@playwright/test";
import { installedPlugins, selectRepoTab } from "./workspace";

const server = process.env.TALOS_STANDALONE_E2E_URL;
test.skip(!server, "Standalone server fixture is disabled.");

async function createProject(page: Page, template = "") {
  const name = `workbench-${randomUUID().slice(0, 8)}`;
  await page.goto(`${server}/new`);
  await page.getByLabel("Project name").fill(name);
  await page.getByLabel("Template").selectOption(template);
  await page.getByRole("button", { name: "Create project" }).click();
  await expect(page).toHaveURL(new RegExp(`/${name}$`));
  return name;
}

async function chooseRowAction(page: Page, name: string, action: string) {
  await page.getByRole("button", { name: `Actions for ${name}`, exact: true }).click();
  await page.getByRole("menuitem", { name: action, exact: true }).click();
}

test("standalone opens without accounts, migrates legacy URL, creates file, and uploads via input and drop", async ({ page }) => {
  await page.goto(`${server}/#repo=missing&active=branches`);
  await expect(page).toHaveURL(/\/missing\/branches$/);

  const project = await createProject(page, "");
  await expect(page.getByText("This repository is empty")).toBeVisible();

  await page.getByRole("button", { name: "Create a file" }).click();
  const createDialog = page.getByRole("dialog", { name: "Create new file" });
  await createDialog.getByLabel("File path").fill("docs/notes.md");
  await createDialog.getByLabel("Contents").fill("# First snapshot\n\nWorkbench notes.\n");
  await createDialog.getByLabel("Commit message").fill("Add first file");
  await createDialog.getByRole("button", { name: "Commit file" }).click();
  await expect(page.getByRole("heading", { name: "First snapshot" })).toBeVisible();

  await page.reload();
  await expect(page.getByRole("heading", { name: "First snapshot" })).toBeVisible();

  await page.goto(`${server}/${project}`);
  await page.getByLabel("Upload files input").setInputFiles([
    { name: "extra.txt", mimeType: "text/plain", buffer: Buffer.from("hello from input\n") },
  ]);
  const uploadDialog = page.getByRole("dialog", { name: "Upload files" });
  await expect(uploadDialog).toBeVisible();
  await uploadDialog.getByRole("button", { name: "Commit upload" }).click();
  await expect(page.getByRole("link", { name: "extra.txt" })).toBeVisible();

  await page.evaluate(() => {
    const dt = new DataTransfer();
    dt.items.add(new File(["dropped content\n"], "dropped.txt", { type: "text/plain" }));
    window.dispatchEvent(new DragEvent("drop", { dataTransfer: dt, bubbles: true, cancelable: true }));
  });
  await expect(uploadDialog).toBeVisible();
  await uploadDialog.getByRole("button", { name: "Commit upload" }).click();
  await expect(page.getByRole("link", { name: "dropped.txt" })).toBeVisible();
});

test("standalone starter supports branch, edit, Actions run, compare, merge, delete, and narrow viewport", async ({ page, request }) => {
  const { ids, templates } = await installedPlugins(request, `${server}/api/plugins`);
  test.skip(!templates.has("fsae-rear-wing") || !ids.has("lapsim"), "Needs the motorsport and lapsim plugins.");
  test.setTimeout(120_000);
  const project = await createProject(page, "fsae-rear-wing");

  const preview = page.waitForResponse(
    (response) => response.url().endsWith(`/api/repos/${project}/lapsim/preview`) &&
      response.request().method() === "POST",
  );
  await page.goto(`${server}/${project}/blob/main/params/vehicle.yaml`);
  await expect(page.getByText("Instant Rust Lap-Sim Preview (Vehicle Setup)")).toBeVisible();
  expect((await preview).status()).toBe(200);
  await expect(page.getByRole("img", { name: "Track outline" })).toBeVisible();

  await selectRepoTab(page, "Branches");
  await page.getByLabel("Branch name").fill("angle-test");
  await page.getByRole("button", { name: "Create from head" }).click();
  await expect(page.getByText("Created angle-test.")).toBeVisible();

  await page.goto(`${server}/${project}/blob/angle-test/params/wing.yaml`);
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  const editor = page.locator(".cm-content");
  const original = await editor.innerText();
  const source = original.replace(
    /(^flap:\n(?:[ \t]+[^\n]*\n)*?[ \t]+aoa_deg: )([-.\d]+)/m,
    (_value, key: string, angle: string) => `${key}${Number(angle) + 1}`,
  );
  await editor.fill(source);
  await page.getByLabel("Commit message", { exact: true }).fill("Change flap angle");
  await page.getByRole("button", { name: "Commit", exact: true }).click();
  await expect(page.getByText(/Committed as/)).toBeVisible();

  await selectRepoTab(page, "Actions");
  await page.getByRole("button", { name: "Run workflow" }).first().click();
  const dialog = page.getByRole("dialog", { name: "Run pipeline workflow" });
  await dialog.getByLabel("Run target revision").selectOption("angle-test");
  await dialog.getByLabel("Commit run outputs back to branch").check();
  await dialog.getByRole("button", { name: /^Run / }).click();
  await expect(page.getByText("Pipeline run completed")).toBeVisible({ timeout: 30_000 });

  await page.goto(`${server}/${project}/compare/main...angle-test`);
  await expect(page.locator('.param-row[data-key="flap.aoa_deg"]')).toContainText("Flap · Angle of attack (°)");
  await expect(page.getByRole("region", { name: "Lap simulation" })).toBeVisible();
  await expect(page.locator(".kpi-strip")).toContainText("Full-car L/D");
  await page.getByRole("tab", { name: "Replay", exact: true }).click();
  await expect(page.getByRole("region", { name: "Lap replay" })).toBeVisible();

  await selectRepoTab(page, "Branches");
  await page.getByLabel("Target branch").selectOption("main");
  await page.getByLabel("Source branch").selectOption("angle-test");
  await page.getByRole("button", { name: "Merge", exact: true }).click();
  await expect(page.getByText(/Merge: fast forward/)).toBeVisible();

  await chooseRowAction(page, "angle-test", "Delete…");
  await page.getByRole("dialog", { name: "Delete branch" }).getByRole("button", { name: "Delete" }).click();
  await expect(page.getByText("Deleted angle-test.")).toBeVisible();

  await page.setViewportSize({ width: 390, height: 844 });
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});

test("release tags and recovery history reflect branch operations", async ({ page }) => {
  const project = await createProject(page);
  await page.getByRole("button", { name: "Create a file" }).click();
  const dialog = page.getByRole("dialog", { name: "Create new file" });
  await dialog.getByLabel("File path").fill("notes.txt");
  await dialog.getByLabel("Contents").fill("Initial geometry\n");
  await dialog.getByLabel("Commit message").fill("Seed notes");
  await dialog.getByRole("button", { name: "Commit file" }).click();
  await expect(page).toHaveURL(new RegExp(`/${project}/blob/`));
  await selectRepoTab(page, "Branches");
  await page.getByLabel("Tag name").fill("design-v1");
  await page.getByLabel("Annotation").fill("Initial geometry");
  await page.getByRole("button", { name: "Create tag" }).click();
  await expect(page.getByRole("link", { name: /design-v1/ })).toBeVisible();
  await page.getByText("Recovery history", { exact: true }).click();
  await expect(page.getByText("refs/tags/design-v1", { exact: true })).toBeVisible();
});

test("blob history link, branch rename, safe delete rejection, and manual text conflict resolution", async ({ page }) => {
  test.setTimeout(120_000);
  const project = await createProject(page, "");

  await page.getByRole("button", { name: "Create a file" }).click();
  const createDialog = page.getByRole("dialog", { name: "Create new file" });
  await createDialog.getByLabel("File path").fill("notes.txt");
  await createDialog.getByLabel("Contents").fill("line1\nbase\nline3\n");
  await createDialog.getByLabel("Commit message").fill("Seed notes");
  await createDialog.getByRole("button", { name: "Commit file" }).click();
  await expect(page.getByRole("link", { name: "History" })).toBeVisible();

  await page.getByRole("link", { name: "History" }).click();
  await expect(page).toHaveURL(/path=notes\.txt/);
  await expect(page.getByRole("cell", { name: "Seed notes" })).toBeVisible();
  await page.getByLabel("Search history").fill("Seed");
  await expect(page.getByRole("cell", { name: "Seed notes" })).toBeVisible();

  await selectRepoTab(page, "Branches");
  await page.getByLabel("Branch name").fill("draft");
  await page.getByRole("button", { name: "Create from head" }).click();
  await expect(page.getByText("Created draft.")).toBeVisible();

  await chooseRowAction(page, "draft", "Rename…");
  const renameDialog = page.getByRole("dialog", { name: "Rename draft" });
  await renameDialog.getByLabel("New name").fill("topic");
  await renameDialog.getByRole("button", { name: "Rename" }).click();
  await expect(page.getByRole("grid", { name: "Branches" }).getByRole("link", { name: "topic", exact: true })).toBeVisible();

  await page.goto(`${server}/${project}/blob/topic/notes.txt`);
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  await page.locator(".cm-content").fill("line1\ntopic\nline3\n");
  await page.getByLabel("Commit message", { exact: true }).fill("Topic edit");
  await page.getByRole("button", { name: "Commit", exact: true }).click();
  await expect(page.getByText(/Committed as/)).toBeVisible();

  await page.goto(`${server}/${project}/blob/main/notes.txt`);
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  await page.locator(".cm-content").fill("line1\nmain\nline3\n");
  await page.getByLabel("Commit message", { exact: true }).fill("Main edit");
  await page.getByRole("button", { name: "Commit", exact: true }).click();
  await expect(page.getByText(/Committed as/)).toBeVisible();

  await page.goto(`${server}/${project}/compare/main...topic`);
  await expect(page.getByText("notes.txt").first()).toBeVisible();

  await selectRepoTab(page, "Branches");
  await chooseRowAction(page, "topic", "Delete…");
  await page.getByRole("dialog", { name: "Delete branch" }).getByRole("button", { name: "Delete" }).click();
  await expect(page.getByRole("alert")).toContainText(/merged|unmerged|not fully merged/i);

  await page.getByLabel("Target branch").selectOption("main");
  await page.getByLabel("Source branch").selectOption("topic");
  await page.getByLabel("Merge strategy").selectOption("squash");
  await page.getByRole("button", { name: "Merge", exact: true }).click();
  await expect(page.getByRole("heading", { name: "Resolve merge conflicts" })).toBeVisible();

  await page.getByRole("button", { name: "Edit resolution" }).click();
  const box = page.getByLabel("Resolved contents");
  await expect(box).toHaveValue(/<<<<<<<|=======/);
  await box.fill("line1\nmerged-clean\nline3\n");
  await page.getByRole("button", { name: "Save resolution" }).click();
  await page.getByRole("button", { name: "Finish merge" }).click();
  await expect(page.getByText("Merged successfully.")).toBeVisible();
});
