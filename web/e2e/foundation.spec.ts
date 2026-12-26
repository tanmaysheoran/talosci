import { expect, test, type Page } from "@playwright/test";
import react from "@vitejs/plugin-react";
import { fileURLToPath } from "node:url";
import { build, type Rollup } from "vite";

const harness = { script: "", styles: "" };

test.beforeAll(async () => {
  test.setTimeout(120_000);
  const result = await build({
    configFile: false,
    root: fileURLToPath(new URL("..", import.meta.url)),
    logLevel: "error",
    plugins: [react()],
    build: {
      write: false,
      copyPublicDir: false,
      rollupOptions: { input: fileURLToPath(new URL("foundationHarness.tsx", import.meta.url)) },
    },
  }) as Rollup.RollupOutput;
  for (const file of result.output) {
    if (file.type === "chunk") harness.script = file.code;
    else if (file.fileName.endsWith(".css")) harness.styles = String(file.source);
  }
});

test.beforeEach(async ({ page }) => {
  await page.route("**/foundation-harness**", (route) => {
    const { pathname } = new URL(route.request().url());
    if (pathname.endsWith(".js")) return route.fulfill({ contentType: "text/javascript", body: harness.script });
    if (pathname.endsWith(".css")) return route.fulfill({ contentType: "text/css", body: harness.styles });
    return route.fulfill({
      contentType: "text/html",
      body: '<!doctype html><link rel="stylesheet" href="/foundation-harness.css"><div id="root"></div>'
        + '<script type="module" src="/foundation-harness.js"></script>',
    });
  });
  await page.goto("/foundation-harness");
  await expect(row(page, "part1.stl")).toBeVisible();
});

const row = (page: Page, name: string) => page.locator(`[data-row-id="${name}"]`);
const text = (page: Page, name: string) => page.getByText(`text of ${name}`);
const selected = (page: Page) => page.getByTestId("selected");
const log = (page: Page) => page.getByTestId("log");
const menu = (page: Page) => page.getByRole("menu");
const item = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true });

test("right-click opens a menu for the row and another right-click replaces it", async ({ page }) => {
  await text(page, "part1.stl").click({ button: "right" });
  await expect(page.getByRole("menu", { name: "part1.stl" })).toBeVisible();
  await expect(selected(page)).toHaveText("part1.stl");
  await text(page, "case.yaml").click({ button: "right" });
  await expect(menu(page)).toHaveCount(1);
  await expect(page.getByRole("menu", { name: "case.yaml" })).toBeVisible();
  await page.mouse.click(700, 600);
  await expect(menu(page)).toHaveCount(0);
});

test("the menu is driven from the keyboard and returns focus to the row", async ({ page }) => {
  await text(page, "part1.stl").click();
  await page.keyboard.press("Shift+F10");
  await expect(menu(page)).toHaveCount(1);
  await expect(item(page, "Open")).toBeFocused();
  await page.keyboard.press("ArrowUp");
  await expect(item(page, "Delete…")).toBeFocused();
  await page.keyboard.press("Home");
  await expect(item(page, "Open")).toBeFocused();
  await page.keyboard.type("res");
  const restore = item(page, "Restore");
  await expect(restore).toBeFocused();
  await expect(restore).toHaveAttribute("aria-description", "This is the current version.");
  await page.keyboard.press("Enter");
  await expect(menu(page)).toHaveCount(1);
  await expect(log(page)).toHaveText("");
  await page.keyboard.press("Escape");
  await expect(menu(page)).toHaveCount(0);
  await expect(row(page, "part1.stl")).toBeFocused();
  await expect(selected(page)).toHaveText("part1.stl");

  await page.keyboard.press("ContextMenu");
  await expect(item(page, "Open")).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(menu(page)).toHaveCount(0);
  await expect(row(page, "part1.stl")).toBeFocused();
  await page.keyboard.press("ContextMenu");
  await page.keyboard.press("Enter");
  await expect(log(page)).toHaveText("open part1.stl");
});

test("the menu button toggles, and scrolling, resizing and window blur close the menu", async ({ page }) => {
  const button = page.getByRole("button", { name: "Actions for part2.stl" });
  await button.click();
  await expect(button).toHaveAttribute("aria-expanded", "true");
  await expect(selected(page)).toHaveText("part2.stl");
  await button.click();
  await expect(menu(page)).toHaveCount(0);
  await expect(button).toHaveAttribute("aria-expanded", "false");
  await expect(button).toBeFocused();

  for (const event of ["scroll", "resize", "blur"]) {
    await button.click();
    await expect(menu(page)).toHaveCount(1);
    await page.evaluate(() => new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve))));
    await page.evaluate((name) => (name === "scroll" ? document : window).dispatchEvent(new Event(name)), event);
    await expect(menu(page)).toHaveCount(0);
  }
});

test("menus stay inside a small viewport and scroll internally", async ({ page }) => {
  await page.setViewportSize({ width: 420, height: 320 });
  await page.getByRole("button", { name: "Many" }).click();
  const inside = async () => {
    const box = (await menu(page).boundingBox())!;
    expect(box.x).toBeGreaterThanOrEqual(0);
    expect(box.y).toBeGreaterThanOrEqual(0);
    expect(box.x + box.width).toBeLessThanOrEqual(420);
    expect(box.y + box.height).toBeLessThanOrEqual(320);
  };
  await inside();
  await page.keyboard.press("End");
  await expect(page.getByRole("menuitemcheckbox", { name: "Item 59" })).toBeInViewport();
  await expect(page.getByRole("menuitemcheckbox", { name: "Item 58" })).toHaveAttribute("aria-checked", "true");
  await page.keyboard.press("Escape");

  await row(page, "wing.step").scrollIntoViewIfNeeded();
  const box = (await row(page, "wing.step").boundingBox())!;
  await page.mouse.click(box.x + box.width - 40, box.y + box.height / 2, { button: "right" });
  await expect(menu(page)).toHaveCount(1);
  await inside();
});

test("the browser menu is left alone for Shift, inputs and selected text", async ({ page }) => {
  const reachedPage = () => page.evaluate(() => new Promise<boolean>((resolve) => {
    window.addEventListener("contextmenu", (event) => resolve(!event.defaultPrevented), { once: true });
  }));
  let native = reachedPage();
  await text(page, "part1.stl").click({ button: "right", modifiers: ["Shift"] });
  expect(await native).toBe(true);
  await expect(menu(page)).toHaveCount(0);

  const word = { position: { x: 6, y: 8 } };
  await text(page, "part1.stl").dblclick(word);
  native = reachedPage();
  await text(page, "part1.stl").click({ button: "right", ...word });
  expect(await native).toBe(true);
  await expect(menu(page)).toHaveCount(0);

  native = reachedPage();
  await text(page, "wing.step").click({ button: "right" });
  expect(await native).toBe(false);
  await expect(menu(page)).toHaveCount(1);
});

test("the contextmenu event of a long press opens the menu at the finger", async ({ page }) => {
  const box = (await text(page, "part2.stl").boundingBox())!;
  const point = { clientX: Math.round(box.x + 10), clientY: Math.round(box.y + 5) };
  await text(page, "part2.stl").evaluate((element, at) => element.dispatchEvent(
    new PointerEvent("contextmenu", { pointerType: "touch", bubbles: true, cancelable: true, ...at }),
  ), point);
  await expect(page.getByRole("menu", { name: "part2.stl" })).toBeVisible();
  const opened = (await menu(page).boundingBox())!;
  expect([opened.x, opened.y]).toEqual([point.clientX, point.clientY]);
});

test("rows are selected like files in a file manager", async ({ page }) => {
  await text(page, "case.yaml").click();
  await text(page, "part2.stl").click({ modifiers: ["Shift"] });
  await expect(selected(page)).toHaveText("case.yaml notes.md part1.stl part2.stl");
  expect(await page.evaluate(() => window.getSelection()?.toString())).toBe("");
  await text(page, "notes.md").click({ modifiers: ["Control"] });
  await expect(selected(page)).toHaveText("case.yaml part1.stl part2.stl");

  await text(page, "part1.stl").click({ button: "right" });
  await expect(page.getByRole("menu", { name: "3 files" })).toBeVisible();
  await expect(item(page, "Open")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await text(page, "wing.step").click({ button: "right" });
  await expect(selected(page)).toHaveText("wing.step");
  await page.keyboard.press("Escape");

  await row(page, "part10.stl").getByRole("link").click();
  await expect(page).toHaveURL(/#part10\.stl$/);
  await expect(selected(page)).toHaveText("wing.step");
});

test("a table is one tab stop and works from the keyboard alone", async ({ page }) => {
  await page.getByRole("button", { name: "Name" }).focus();
  await page.keyboard.press("Tab");
  await expect(row(page, "case.yaml")).toBeFocused();
  await expect(selected(page)).toHaveText("");
  await page.keyboard.press("ArrowDown");
  await expect(row(page, "notes.md")).toBeFocused();
  await expect(selected(page)).toHaveText("notes.md");
  await page.keyboard.press("Shift+ArrowDown");
  await expect(selected(page)).toHaveText("notes.md part1.stl");
  await page.keyboard.press("Control+ArrowDown");
  await page.keyboard.press("Control+ArrowDown");
  await page.keyboard.press("Space");
  await expect(selected(page)).toHaveText("notes.md part1.stl part10.stl");
  await page.keyboard.press("Enter");
  await expect(log(page)).toHaveText("open part10.stl");
  await page.keyboard.press("Control+a");
  await expect(selected(page)).toHaveText("case.yaml notes.md part1.stl part10.stl part2.stl wing.step");
  await page.keyboard.press("Escape");
  await expect(selected(page)).toHaveText("");
});

test("each layer closes alone on Escape and hands focus back", async ({ page }) => {
  const opener = page.getByRole("button", { name: "Open dialog" });
  await opener.click();
  const outer = page.getByRole("dialog", { name: "Outer" });
  await expect(outer).toBeFocused();
  await page.keyboard.press("Shift+Tab");
  await expect(outer.getByRole("button", { name: "Last" })).toBeFocused();
  await page.keyboard.press("Tab");
  await expect(outer.getByRole("button", { name: "Close dialog" })).toBeFocused();

  const inner = outer.getByRole("button", { name: "Dialog menu" });
  await inner.click();
  await page.keyboard.press("Escape");
  await expect(menu(page)).toHaveCount(0);
  await expect(outer).toBeVisible();
  await expect(inner).toBeFocused();

  await inner.click();
  await item(page, "Delete…").click();
  const confirm = page.getByRole("dialog", { name: "Delete files" });
  await expect(confirm.getByRole("button", { name: "Cancel" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(confirm).toHaveCount(0);
  await expect(outer).toBeVisible();
  await expect(inner).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(outer).toHaveCount(0);
  await expect(opener).toBeFocused();
});

test("a form dialog submits with Enter and keeps a failed submission open", async ({ page }) => {
  await text(page, "part1.stl").click();
  await page.keyboard.press("F2");
  const dialog = page.getByRole("dialog", { name: "Rename file" });
  const field = dialog.getByLabel("Path");
  await expect(field).toBeFocused();
  await page.keyboard.type("part2");
  await expect(field).toHaveValue("part2.stl");
  await page.keyboard.press("Enter");
  await expect(dialog.getByRole("button", { name: "Rename" })).toBeDisabled();
  await expect(dialog.getByRole("alert")).toHaveText("part2.stl already exists.");
  await field.fill("");
  await page.keyboard.press("Enter");
  await expect(dialog.getByRole("alert")).toHaveText("Path is required.");
  await field.fill("part1b.stl");
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0);
  await expect(row(page, "part1b.stl")).toBeVisible();
  await expect(row(page, "part2.stl")).toBeFocused();
});

test("focus moves to the nearest row when the focused one is deleted", async ({ page }) => {
  await text(page, "part1.stl").click();
  await page.keyboard.press("ContextMenu");
  await page.keyboard.press("End");
  await page.keyboard.press("Enter");
  await page.getByRole("dialog", { name: "Delete files" }).getByRole("button", { name: "Delete" }).click();
  await expect(row(page, "part1.stl")).toHaveCount(0);
  await expect(row(page, "part2.stl")).toBeFocused();
  await expect(selected(page)).toHaveText("");
});

test("copying and failures are reported at the bottom of the page", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await text(page, "part1.stl").click({ button: "right" });
  await item(page, "Fail").click();
  await expect(page.getByRole("alert")).toContainText("The server refused.");
  await text(page, "part1.stl").click({ button: "right" });
  await item(page, "Copy path").click();
  await expect(page.getByRole("status")).toHaveText("Copied path.");
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("part1.stl");
  await page.mouse.move(700, 20);
  await expect(page.getByRole("status")).toHaveCount(0, { timeout: 6000 });
  await page.getByRole("button", { name: "Dismiss" }).click();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("shortcuts stay quiet while typing or while a layer is open, except with Ctrl", async ({ page }) => {
  await page.keyboard.press("?");
  await expect(log(page)).toHaveText("mod+k, g c, ?");
  await page.keyboard.press("g");
  await page.keyboard.press("c");
  await expect(log(page)).toHaveText("go code");

  await page.getByLabel("Filter").focus();
  await page.keyboard.type("gc?");
  await expect(page.getByLabel("Filter")).toHaveValue("gc?");
  await expect(log(page)).toHaveText("go code");
  await page.keyboard.press("Control+k");
  await expect(log(page)).toHaveText("search");

  await page.getByRole("button", { name: "Open dialog" }).click();
  await page.keyboard.press("?");
  await expect(log(page)).toHaveText("search");
});

test("sorting is remembered", async ({ page }) => {
  const names = () => page.locator("[data-row-id]").evaluateAll((rows) => rows.map((entry) => entry.getAttribute("data-row-id")));
  const header = page.getByRole("columnheader", { name: "Name" });
  expect(await names()).toEqual(["case.yaml", "notes.md", "part1.stl", "part2.stl", "part10.stl", "wing.step"]);
  await expect(header).toHaveAttribute("aria-sort", "ascending");
  await header.getByRole("button").click();
  await expect(header).toHaveAttribute("aria-sort", "descending");
  await page.reload();
  await expect(header).toHaveAttribute("aria-sort", "descending");
  expect((await names())[0]).toBe("wing.step");
});
