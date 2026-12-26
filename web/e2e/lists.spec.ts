import { expect, test, type Page, type Route } from "@playwright/test";

const snapshot = "a".repeat(64);
const shots = process.env.TALOS_SHOTS;

const projects = [
  {
    id: "wing", name: "Front wing", description: "Two element front wing with endplate study", role: "admin",
    regulation_profile: "fsae-2026", branch_count: 3, updated_at: "2026-12-20T10:00:00Z",
    latest_snapshot: {
      id: snapshot, message: "Increase flap chord and re-run the coarse CFD sweep", author: "Ana Ruiz",
      actor_type: "human", timestamp: "2026-12-20T10:00:00Z", gate_summary: { passed: 4, warned: 1, failed: 0 },
    },
    last_run: { id: "run-done", profile: "fast", state: "completed" },
  },
  {
    id: "duct", name: "Cooling duct part10", role: "write", branch_count: 1, updated_at: "2026-12-24T10:00:00Z",
    latest_snapshot: {
      id: "b".repeat(64), message: "Initial import", author: "bo", actor_type: "human",
      timestamp: "2026-12-24T10:00:00Z", gate_summary: { passed: 0, warned: 0, failed: 0 },
    },
  },
  { id: "gone", name: "Missing case", role: "read", error: "Folder not found" },
];

const basePull = {
  description: "", head_snapshot: snapshot, base_snapshot: "c".repeat(64), mergeable: true, blockers: [],
  review_summary: { approvals: [], approval_count: 1, changes_requested: [], review_count: 1 },
};

const baseRun = { kind: "pipeline", profile: "fast", rev: snapshot, branch: null, atr_units: 0.0125 };

async function mock(page: Page) {
  const calls: { method: string; path: string; body: unknown }[] = [];
  const pulls = [
    {
      ...basePull, number: 3, title: "Thicker bracket", state: "open", source_branch: "study/bracket",
      target_branch: "main", author: "ana", latest_run_id: "run-done", latest_run: { id: "run-done", state: "completed" },
      created_at: "2026-12-10T00:00:00Z", updated_at: "2026-12-22T00:00:00Z",
    },
    {
      ...basePull, number: 2, title: "Longer endplate with a very long descriptive title that must truncate",
      state: "open", source_branch: "study/endplate-revision-with-a-long-name", target_branch: "main", author: "bo",
      latest_run_id: null, latest_run: null,
      review_summary: { approvals: [], approval_count: 0, changes_requested: ["ana"], review_count: 1 },
      created_at: "2026-12-11T00:00:00Z", updated_at: "2026-12-25T00:00:00Z",
    },
  ];
  const runs = [
    {
      ...baseRun, id: "run-done-0001", title: "Fast check", state: "completed", actor: "ana",
      created_at: "2026-12-24T09:00:00Z", started_at: "2026-12-24T09:00:00Z", duration_seconds: 75,
    },
    {
      ...baseRun, id: "run-live-0002", title: "Full sweep of the front wing", state: "running", profile: "full",
      actor: "local", created_at: "2026-12-25T09:00:00Z", started_at: "2026-12-25T09:00:00Z",
    },
  ];
  let polls = 0;
  const branches = ["main", "study/bracket", "study/endplate-revision-with-a-long-name"]
    .map((name) => ({ name, target: snapshot, is_current: name === "main" }));

  await page.route(/\/wing\/(pulls|actions)/, async (route) => {
    if (route.request().resourceType() !== "document") return route.fallback();
    const response = await route.fetch();
    return route.fulfill({ response, body: (await response.text()).replace("<head>", '<head><base href="/" />') });
  });
  await page.route("**/api/**", async (route: Route) => {
    const request = route.request();
    const { pathname, searchParams } = new URL(request.url());
    const method = request.method();
    if (method !== "GET") calls.push({ method, path: pathname, body: request.postDataJSON() });
    const json = (body: unknown, status = 200) => route.fulfill({ status, json: body });
    if (pathname === "/api/health") return json({ ok: true });
    if (pathname === "/api/session") return json({ user: { username: "local", admin: true }, mode: "local" });
    if (pathname === "/api/plugins") return json({ plugins: [] });
    if (pathname === "/api/projects") return json({ projects, default: "wing", mode: "local" });
    if (pathname === "/api/repos/wing/status") {
      await new Promise((resolve) => setTimeout(resolve, 200));
      return json({
        repo_root: "/work/wing",
        status: {
          branch: "main", head_snapshot: snapshot, staged: [], modified: [], deleted: [], untracked: [],
          lazy_unhydrated: [], locks: [], conflicts: [],
        },
        branches,
        pipeline: {
          project: { name: "Front wing", regulation_profile: "fsae-2026" },
          budgets: { run_max_atr_units: 1, agent_max_atr_units: 1, monthly_atr_cap: 1 },
          profiles: ["fast", "full"], stages: [],
        },
      });
    }
    if (pathname === "/api/repos/wing/snapshots") return json({ branch: "main", branches, snapshots: [] });
    if (pathname === "/api/repos/wing/pulls" && method === "GET") {
      const state = searchParams.get("state") ?? "open";
      const list = pulls.filter((pull) => state === "all" || pull.state === state);
      return json({ pulls: list, open_count: list.length });
    }
    if (pathname === "/api/repos/wing/pulls/3" && method === "PATCH") {
      pulls[0].state = (request.postDataJSON() as { state: string }).state;
      return json(pulls[0]);
    }
    if (pathname === "/api/repos/wing/runs" && method === "GET") {
      polls += 1;
      return json({ runs });
    }
    if (pathname === "/api/repos/wing/runs" && method === "POST") return json({ ...runs[0], id: "run-new" }, 202);
    if (pathname === "/api/repos/wing/runs/run-live-0002/cancel") {
      runs[1].state = "cancelled";
      return json(runs[1]);
    }
    if (pathname === "/api/repos/wing/runs/run-done-0001/log") return route.fulfill({ body: "log line\n" });
    return json({ detail: "Unexpected test request" }, 404);
  });

  return {
    calls,
    polls: () => polls,
    addRun: () => runs.unshift({
      ...baseRun, id: "run-next-0003", title: "Queued run", state: "queued", actor: "local",
      created_at: "2026-12-26T09:00:00Z", started_at: "2026-12-26T09:00:00Z",
    }),
  };
}

const rows = (page: Page) => page.locator("tbody tr[data-row-id]");
const ids = (page: Page) => rows(page).evaluateAll((list) => list.map((row) => (row as HTMLElement).dataset.rowId));
const item = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true });

test("projects sort by update, remember the sort and open a row menu", async ({ page, context }) => {
  await context.grantPermissions(["clipboard-read", "clipboard-write"]);
  await mock(page);
  await page.goto("/");
  await expect(rows(page)).toHaveCount(3);
  expect(await ids(page)).toEqual(["duct", "wing", "gone"]);
  await expect(page.getByRole("columnheader", { name: "Role" })).toHaveCount(0);

  await page.getByRole("button", { name: "Name", exact: true }).click();
  expect(await ids(page)).toEqual(["duct", "wing", "gone"]);
  await page.getByRole("button", { name: "Name", exact: true }).click();
  expect(await ids(page)).toEqual(["gone", "wing", "duct"]);
  await page.reload();
  await expect(rows(page)).toHaveCount(3);
  expect(await ids(page)).toEqual(["gone", "wing", "duct"]);

  await page.locator("body").press("/");
  await expect(page.getByRole("searchbox", { name: "Filter projects" })).toBeFocused();

  await page.locator('[data-row-id="wing"] td').nth(1).click({ button: "right" });
  await expect(page.getByRole("menu", { name: "Front wing" })).toBeVisible();
  await item(page, "Copy name").click();
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe("Front wing");

  await page.locator('[data-row-id="wing"] td').nth(1).click();
  await page.locator('[data-row-id="duct"] td').nth(1).click({ modifiers: ["Control"] });
  await page.locator('[data-row-id="duct"] td').nth(1).click({ button: "right" });
  await expect(page.getByRole("menuitem")).toHaveText(["Copy 2 names", "Copy as table"]);
});

test("a pull request closes and reopens from its menu", async ({ page }) => {
  const api = await mock(page);
  await page.goto("/wing/pulls?state=all");
  await expect(rows(page)).toHaveCount(2);
  expect(await ids(page)).toEqual(["2", "3"]);
  await page.getByRole("button", { name: "Actions for #3" }).click();
  await item(page, "Close").click();
  await expect(page.locator('[data-row-id="3"]')).toContainText("closed");
  await page.locator('[data-row-id="3"]').click({ button: "right", position: { x: 5, y: 5 } });
  await item(page, "Reopen").click();
  await expect(page.locator('[data-row-id="3"]')).toContainText("open");
  expect(api.calls).toEqual([
    { method: "PATCH", path: "/api/repos/wing/pulls/3", body: { state: "closed" } },
    { method: "PATCH", path: "/api/repos/wing/pulls/3", body: { state: "open" } },
  ]);
});

test("a link opens the new pull request dialog with both branches on a cold load", async ({ page }) => {
  await mock(page);
  await page.goto("/wing/pulls?new=1&source=study%2Fendplate-revision-with-a-long-name&target=study%2Fbracket");
  const dialog = page.getByRole("dialog", { name: "New pull request" });
  await expect(dialog.getByLabel("Source branch (head)")).toHaveValue("study/endplate-revision-with-a-long-name");
  await expect(dialog.getByLabel("Target branch (base)")).toHaveValue("study/bracket");
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toHaveCount(0);
  expect(new URL(page.url()).search).toBe("");
});

test("sorting, selection, focus and the menu survive polling", async ({ page }) => {
  const api = await mock(page);
  await page.goto("/wing/actions");
  await expect(rows(page)).toHaveCount(2);
  expect(await ids(page)).toEqual(["run-live-0002", "run-done-0001"]);
  await page.getByRole("button", { name: "Actor", exact: true }).click();
  await page.locator('[data-row-id="run-done-0001"] td').nth(2).click();
  await page.locator('[data-row-id="run-done-0001"]').press("Shift+F10");
  await expect(page.getByRole("menu")).toBeVisible();
  const before = api.polls();
  api.addRun();
  await expect.poll(api.polls, { timeout: 10_000 }).toBeGreaterThan(before + 1);
  await expect(rows(page)).toHaveCount(3);
  await expect(page.getByRole("menu")).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(page.locator('[data-row-id="run-done-0001"]')).toBeFocused();
  await expect(page.locator('[data-row-id="run-done-0001"]')).toHaveAttribute("aria-selected", "true");
  expect(await ids(page)).toEqual(["run-done-0001", "run-next-0003", "run-live-0002"]);

  await page.getByRole("combobox", { name: "Filter by state" }).selectOption("queued");
  await expect(rows(page)).toHaveCount(1);
});

test("run again opens a prefilled dialog and cancel asks first", async ({ page }) => {
  const api = await mock(page);
  await page.goto("/wing/actions");
  await page.getByRole("button", { name: "Actions for run run-live" }).click();
  await item(page, "Cancel run…").click();
  const confirm = page.getByRole("dialog", { name: "Cancel run" });
  await confirm.getByRole("button", { name: "Keep running" }).click();
  expect(api.calls).toEqual([]);
  await page.getByRole("button", { name: "Actions for run run-live" }).click();
  await item(page, "Cancel run…").click();
  await confirm.getByRole("button", { name: "Cancel run" }).click();
  await expect(page.locator('[data-row-id="run-live-0002"]')).toContainText("cancelled");
  expect(api.calls[0].path).toBe("/api/repos/wing/runs/run-live-0002/cancel");

  await page.getByRole("button", { name: "Actions for run run-live" }).click();
  await expect(item(page, "Cancel run…")).toHaveCount(0);
  await item(page, "Run again…").click();
  const dialog = page.getByRole("dialog", { name: "Run pipeline workflow" });
  await expect(dialog.getByLabel("Profile")).toHaveValue("full");
  await expect(dialog.getByLabel("Run target revision")).toHaveValue(snapshot);
  expect(api.calls).toHaveLength(1);
  await dialog.getByRole("button", { name: "Run full" }).click();
  await expect.poll(() => api.calls.length).toBe(2);
  expect(api.calls[1]).toEqual({ method: "POST", path: "/api/repos/wing/runs", body: { profile: "full", rev: snapshot } });
});

for (const theme of ["obsidian", "daylight"]) {
  for (const width of [1440, 390]) {
    test(`lists fit ${width}px in the ${theme} theme`, async ({ page }) => {
      await mock(page);
      await page.addInitScript((value) => window.localStorage.setItem("talosci-theme", value), theme);
      await page.setViewportSize({ width, height: 800 });
      for (const [name, path, count] of [["projects", "/", 3], ["pulls", "/wing/pulls?state=all", 2], ["runs", "/wing/actions", 2]] as const) {
        await page.goto(path);
        await expect(rows(page)).toHaveCount(count);
        const overflow = await page.evaluate(() => [
          document.documentElement.scrollWidth - document.documentElement.clientWidth,
          ...[...document.querySelectorAll(".table-scroll")].map((node) => node.scrollWidth - node.clientWidth),
        ]);
        expect(overflow, `${name} overflow`).toEqual([0, 0]);
        if (shots) await page.screenshot({ path: `${shots}/${name}-${theme}-${width}.png` });
      }
    });
  }
}
