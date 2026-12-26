import { expect, test, type Page } from "@playwright/test";
import type { EnrichedDiffPayload } from "../src/types";
import { BASE_SHA, mockRepoRoutes, reviewDiff } from "./reviewFixtures";

test.use({ permissions: ["clipboard-read", "clipboard-write"] });

function diff(): EnrichedDiffPayload {
  const payload = reviewDiff();
  payload.files.push(
    {
      path: "params/wing.yaml",
      status: "modified",
      kind: "parameters",
      param_diffs: [
        { key_path: "flap.aoa_deg", change: "modified", old_value: 12.000000001, new_value: 14, numeric_delta: 1.999999999, pct_delta: 16.6667 },
        { key_path: "flap.chord_mm", change: "modified", old_value: 200, new_value: 300, numeric_delta: 100, pct_delta: 50 },
        { key_path: "notes", change: "added", new_value: { tag: "v2" } },
      ],
    },
    {
      path: "build/summary.json",
      status: "modified",
      kind: "parameters",
      param_diffs: [{ key_path: "drag", change: "modified", old_value: 1, new_value: 2, numeric_delta: 1, pct_delta: 100 }],
    },
  );
  payload.gates = [
    { name: "max_drag", stage: "review", severity: "fail", expression: "drag < 1.5", status: "fail", detail: "drag is 2" },
  ];
  return payload;
}

const row = (page: Page, key: string) => page.locator(`.param-row[data-key="${key}"]`);
const items = (page: Page) => page.getByRole("menu").locator('[role="menuitem"] .menu-label');
const clipboard = (page: Page) => page.evaluate(() => navigator.clipboard.readText());

async function open(page: Page) {
  await mockRepoRoutes(page, { diff: diff() });
  await page.goto("/wing/compare/main...topic");
  await expect(row(page, "flap.aoa_deg")).toBeVisible();
}

test("a parameter row copies full values and opens the file at base", async ({ page }) => {
  await open(page);
  await row(page, "flap.aoa_deg").click({ button: "right" });
  await expect(items(page)).toHaveText([
    "Open file at base", "Open file at head",
    "Copy key path", "Copy base value", "Copy head value", "Copy row (tab separated)",
  ]);
  await page.getByRole("menuitem", { name: "Copy base value" }).click();
  await expect(page.getByRole("status").filter({ hasText: "Copied base value." })).toBeVisible();
  expect(await clipboard(page)).toBe("12.000000001");

  await row(page, "notes").getByRole("button", { name: "Actions for notes" }).click();
  await expect(page.getByRole("menuitem", { name: "Copy base value" })).toHaveAttribute("aria-disabled", "true");
  await page.getByRole("menuitem", { name: "Copy head value" }).click();
  await expect.poll(() => clipboard(page)).toBe('{"tag":"v2"}');

  await row(page, "flap.aoa_deg").getByRole("button", { name: "Actions for flap.aoa_deg" }).click();
  await page.getByRole("menuitem", { name: "Open file at base" }).click();
  await expect(page).toHaveURL(new RegExp(`/wing/blob/${BASE_SHA}/params/wing\\.yaml$`));
});

test("several selected rows copy together from the keyboard", async ({ page }) => {
  await open(page);
  await row(page, "flap.aoa_deg").locator(".param-col-base").click();
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("Shift+F10");
  await expect(items(page)).toHaveText(["Copy 2 key paths", "Copy 2 rows as table"]);
  await page.getByRole("menuitem", { name: "Copy 2 key paths" }).click();
  await expect.poll(() => clipboard(page)).toBe("flap.aoa_deg\nflap.chord_mm");
});

test("a file header collapses the others and copies its table", async ({ page }) => {
  await open(page);
  await page.getByRole("button", { name: "Actions for params/wing.yaml" }).click();
  await expect(items(page)).toHaveText([
    "Collapse", "Collapse all others", "Open file at base", "Open file at head", "Copy path", "Copy changes as table",
  ]);
  await page.getByRole("menuitem", { name: "Copy changes as table" }).click();
  await expect.poll(async () => (await clipboard(page)).split("\n").length).toBe(4);

  await page.locator(".param-group-head", { hasText: "build/summary.json" }).click();
  await expect(row(page, "drag")).toBeVisible();
  await page.locator(".param-group-head", { hasText: "build/summary.json" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Collapse all others" }).click();
  await expect(row(page, "drag")).toBeVisible();
  await expect(row(page, "flap.aoa_deg")).toHaveCount(0);
});

test("n and p walk the changes, opening collapsed files", async ({ page }) => {
  await open(page);
  await expect(row(page, "drag")).toHaveCount(0);
  await page.keyboard.press("p");
  await expect(row(page, "drag")).toBeFocused();
  await expect(row(page, "drag")).toBeInViewport();
  await page.keyboard.press("n");
  await expect(row(page, "notes")).toBeFocused();
  await page.keyboard.press("n");
  await expect(row(page, "flap.aoa_deg")).toBeFocused();
  await page.keyboard.press("n");
  await expect(row(page, "flap.chord_mm")).toBeFocused();
});

test("the sort is remembered and gates copy their expression", async ({ page }) => {
  await open(page);
  const keys = () => page.locator(".params-tables-pane .param-row").evaluateAll(
    (rows) => rows.map((element) => element.getAttribute("data-key")),
  );
  expect(await keys()).toEqual(["notes", "flap.aoa_deg", "flap.chord_mm"]);
  await page.getByLabel("Sort").selectOption("change");
  expect(await keys()).toEqual(["flap.chord_mm", "flap.aoa_deg", "notes"]);
  await page.reload();
  await expect(page.getByLabel("Sort")).toHaveValue("change");
  expect(await keys()).toEqual(["flap.chord_mm", "flap.aoa_deg", "notes"]);

  await page.getByRole("button", { name: "Actions for max_drag" }).click();
  await page.getByRole("menuitem", { name: "Copy expression" }).click();
  await expect.poll(() => clipboard(page)).toBe("drag < 1.5");
});
