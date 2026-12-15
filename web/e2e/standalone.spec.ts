import { randomUUID } from "node:crypto";
import { expect, test, type Page } from "@playwright/test";
import { selectRepoTab } from "./workspace";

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

test("standalone opens without accounts, migrates legacy URL, creates file, and uploads via input and drop", async ({ page }) => {
  await page.goto(`${server}/#repo=missing&active=branches`);
  await expect(page).toHaveURL(/\/missing\/branches$/);

  const project = await createProject(page, "");
  await expect(page.getByText("This repository is empty")).toBeVisible();

  // Create a file
  await page.getByRole("button", { name: "Create a file" }).click();
  const createDialog = page.getByRole("dialog", { name: "Create new file" });
  await createDialog.getByLabel("File path").fill("docs/notes.md");
  await createDialog.getByLabel("Contents").fill("# First snapshot\n\nWorkbench notes.\n");
  await createDialog.getByLabel("Commit message").fill("Add first file");
  await createDialog.getByRole("button", { name: "Commit file" }).click();
  await expect(page.getByRole("heading", { name: "First snapshot" })).toBeVisible();

  // Cold reload on nested blob URL works with <base href="/">
  await page.reload();
  await expect(page.getByRole("heading", { name: "First snapshot" })).toBeVisible();

  // Upload through file input
  await page.goto(`${server}/${project}`);
  await page.getByLabel("Upload files input").setInputFiles([
    { name: "extra.txt", mimeType: "text/plain", buffer: Buffer.from("hello from input\n") },
  ]);
  const uploadDialog = page.getByRole("dialog", { name: "Upload files" });
  await expect(uploadDialog).toBeVisible();
  await uploadDialog.getByRole("button", { name: "Commit upload" }).click();
  await expect(page.getByRole("link", { name: "extra.txt" })).toBeVisible();

  // Upload through synthetic drag-and-drop
  await page.evaluate(() => {
    const dt = new DataTransfer();
    dt.items.add(new File(["dropped content\n"], "dropped.txt", { type: "text/plain" }));
    window.dispatchEvent(new DragEvent("drop", { dataTransfer: dt, bubbles: true, cancelable: true }));
  });
  await expect(uploadDialog).toBeVisible();
  await uploadDialog.getByRole("button", { name: "Commit upload" }).click();
  await expect(page.getByRole("link", { name: "dropped.txt" })).toBeVisible();
});

test("standalone starter supports branch, edit, Actions run, compare, merge, delete, and narrow viewport", async ({ page }) => {
  test.setTimeout(120_000);
  const project = await createProject(page, "fsae-rear-wing");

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

  await selectRepoTab(page, "Branches");
  await page.getByLabel("Target branch").selectOption("main");
  await page.getByLabel("Source branch").selectOption("angle-test");
  await page.getByRole("button", { name: "Merge", exact: true }).click();
  await expect(page.getByText(/Merge: fast forward/)).toBeVisible();

  // Delete branch via custom Confirm Dialog
  await page.getByLabel("Target branch").selectOption("angle-test");
  await page.getByRole("button", { name: "Delete branch", exact: true }).click();
  await page.getByRole("dialog", { name: "Delete branch" }).getByRole("button", { name: "Delete" }).click();
  await expect(page.getByText("Deleted angle-test.")).toBeVisible();

  // Narrow viewport has zero horizontal overflow
  await page.setViewportSize({ width: 390, height: 844 });
  await expect.poll(() => page.evaluate(() => document.documentElement.scrollWidth)).toBeLessThanOrEqual(390);
});
