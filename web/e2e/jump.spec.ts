import { expect, test, type Page } from "@playwright/test";
import { HEAD_SHA, mockRepoRoutes } from "./reviewFixtures";

const PATHS = ["params/wing.yaml", "params/flap.yaml", "build/rear_wing.stl", "docs/notes.md"];

async function open(page: Page, options: { treeDelayMs?: number; path?: string } = {}) {
  const revs: string[] = [];
  await mockRepoRoutes(page, {
    handleOperation: async (route, url, operation) => {
      if (operation !== "tree") return false;
      revs.push(url.searchParams.get("rev") ?? "");
      await new Promise((resolve) => setTimeout(resolve, options.treeDelayMs ?? 0));
      await route.fulfill({ json: { rev: HEAD_SHA, entries: PATHS.map((path) => ({ path, artifact_id: "1".repeat(64) })) } });
      return true;
    },
  });
  await page.goto(options.path ?? "/wing");
  await expect(page.getByRole("combobox", { name: "Jump to" })).toBeVisible();
  if (!options.path) await expect(page.getByRole("navigation", { name: "Repository sections" })).toBeVisible();
  return { revs };
}

const box = (page: Page) => page.getByRole("combobox", { name: "Jump to" });
const results = (page: Page) => page.getByRole("listbox", { name: "Jump results" });
const selected = (page: Page) => results(page).locator('[role="option"][aria-selected="true"]');

test("Ctrl+K jumps to a file from the keyboard and remembers it", async ({ page }) => {
  const mock = await open(page);
  await page.keyboard.press("Control+k");
  await expect(box(page)).toBeFocused();
  const tabs = await page.getByRole("navigation", { name: "Repository sections" }).getByRole("link").allInnerTexts();
  await expect(results(page).getByRole("group", { name: "Pages" }).getByRole("option")).toHaveText(tabs);

  await box(page).fill("wing");
  await expect(results(page).getByRole("group", { name: "Files" }).getByRole("option").first()).toHaveText("params/wing.yaml");
  await expect(box(page)).toHaveAttribute("aria-activedescendant", (await selected(page).getAttribute("id"))!);
  await page.keyboard.press("ArrowDown");
  await expect(selected(page)).toHaveText("build/rear_wing.stl");
  await page.keyboard.press("ArrowUp");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/wing\/blob\/topic\/params\/wing\.yaml$/);
  await expect(results(page)).toHaveCount(0);

  await page.keyboard.press("t");
  await expect(box(page)).toBeFocused();
  await expect(box(page)).toHaveAttribute("placeholder", "Jump to file…");
  await expect(results(page).getByRole("group")).toHaveCount(1);
  await expect(results(page).getByRole("option").first()).toHaveText("params/wing.yaml");

  await page.keyboard.press("Escape");
  await page.keyboard.press("g");
  await page.keyboard.press("b");
  await expect(page).toHaveURL(/\/wing\/branches$/);
  const requested = mock.revs.length;
  await page.keyboard.press("t");
  await expect(results(page).getByRole("option").first()).toHaveText("params/wing.yaml");
  expect(mock.revs).toHaveLength(requested);
  expect(mock.revs).toContain(HEAD_SHA);
});

test("Escape clears then closes, outside click closes and Ctrl+Enter opens a tab", async ({ page, context }) => {
  await open(page);
  await box(page).click();
  await box(page).fill("flap");
  await page.keyboard.press("Escape");
  await expect(box(page)).toHaveValue("");
  await expect(results(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(results(page)).toHaveCount(0);

  await page.keyboard.press("Control+k");
  await page.mouse.click(5, 400);
  await expect(results(page)).toHaveCount(0);

  await page.keyboard.press("Control+k");
  await box(page).fill("branches");
  const tab = context.waitForEvent("page");
  await page.keyboard.press("Control+Enter");
  expect((await tab).url()).toMatch(/\/wing\/branches$/);
  await expect(page).toHaveURL(/\/wing$/);
});

test("the box works before the file list has arrived", async ({ page }) => {
  await open(page, { treeDelayMs: 3000 });
  await page.keyboard.press("Control+k");
  await expect(page.getByRole("banner").getByText("Loading files…")).toBeVisible();
  await box(page).fill("audit");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/wing\/audit$/);
});

test("actions switch the theme and go sequences and the shortcut list work", async ({ page }) => {
  await open(page);
  await page.keyboard.press("Control+k");
  await box(page).fill("switch theme to light");
  await page.keyboard.press("Enter");
  await expect(page.locator("html")).toHaveAttribute("data-theme", "daylight");

  await page.keyboard.press("g");
  await page.keyboard.press("b");
  await expect(page).toHaveURL(/\/wing\/branches$/);

  await page.keyboard.press("?");
  const help = page.getByRole("dialog", { name: "Keyboard shortcuts" });
  await expect(help).toContainText("Go to Branches");
  await expect(help).toContainText("Jump to file");
  await expect(help).toContainText("Wireframe");
  await page.keyboard.press("Escape");
  await expect(help).toHaveCount(0);
});

test("outside a repository only projects and actions are offered", async ({ page }) => {
  await open(page, { path: "/" });
  await page.keyboard.press("t");
  await expect(results(page)).toHaveCount(0);
  await page.keyboard.press("Control+k");
  await expect(results(page).getByRole("group", { name: "Projects" }).getByRole("option")).toHaveText(["wing"]);
  await expect(results(page).getByRole("group", { name: "Actions" })).toBeVisible();
  await expect(results(page).getByRole("group")).toHaveCount(2);
});
