import { expect, test, type Page, type Route } from "@playwright/test";

const id = (letter: string) => letter.repeat(64);
const [ROOT, MIDDLE, HEAD, DRAFT] = ["a", "b", "c", "d"].map(id);

const snapshot = (snapshotId: string, parents: string[], message: string, day: number, tags: string[] = []) => ({
  id: snapshotId, parents, message, tags, author: "Asha Rao <asha@example.com>", actor_type: day === 2 ? "agent" : "human",
  timestamp: `2026-03-0${day}T10:00:00Z`, gate_summary: { passed: day, warned: 0, failed: 0 }, derivation_count: day,
});

const history = [
  snapshot(HEAD, [MIDDLE], "Raise flap angle and retune endplate spacing for the high downforce study", 3, ["design-v10"]),
  snapshot(DRAFT, [ROOT], "Draft nose cone", 4),
  snapshot(MIDDLE, [ROOT], "Add endplate slots", 2, ["design-v2"]),
  snapshot(ROOT, [], "Seed wing geometry", 1),
];

interface Options {
  role?: "write" | "admin";
  mode?: "local" | "server";
  pending?: boolean;
}

async function mockRefs(page: Page, { role = "admin", mode = "local", pending = false }: Options = {}) {
  const requests: { method: string; path: string; body: unknown }[] = [];
  const branches = [
    { name: "draft/nose-cone-with-a-very-long-descriptive-branch-name", target: DRAFT, is_current: false },
    { name: "main", target: HEAD, is_current: true },
    { name: "study", target: MIDDLE, is_current: false },
  ];
  await page.route("**/api/**", async (route: Route) => {
    const request = route.request();
    const url = new URL(request.url());
    const path = url.pathname.replace("/api/", "");
    const json = (body: unknown, status = 200) => route.fulfill({ status, json: body });
    if (request.method() !== "GET") {
      requests.push({ method: request.method(), path: path + url.search, body: request.postDataJSON() });
      if (request.method() === "DELETE" && path === "repos/wing/branches") return json({ detail: "Branch 'study' is not fully merged." }, 409);
      return json({ name: "ok", target: HEAD });
    }
    if (path === "health") return json({ ok: true });
    if (path === "session") return json({ user: { username: "asha", admin: false }, mode });
    if (path === "plugins") return json({ plugins: [] });
    if (path === "projects") return json({ projects: [{ id: "wing", name: "wing", role }], default: "wing", mode });
    if (path === "repos/wing/status") {
      return json({
        repo_root: "wing",
        status: {
          branch: "main", head_snapshot: HEAD, staged: [], modified: [], deleted: [], untracked: [], lazy_unhydrated: [], conflicts: [],
          locks: [
            { path: "cad/rear_wing_endplate_assembly.step", owner: "ravi", branch: "main", reason: "Editing endplate geometry" },
            { path: "cad/nose.stl", owner: "asha", branch: "study", reason: "" },
          ],
        },
        branches,
        pipeline: null,
      });
    }
    if (path === "repos/wing/snapshots") return json({ branches, snapshots: history });
    if (path === "repos/wing/tags") {
      return json([
        { name: "design-v10", target: HEAD, annotation: { creator: "Asha Rao", message: "Track day", created_at: "2026-03-03T12:00:00Z" } },
        { name: "design-v2", target: MIDDLE, annotation: null },
      ]);
    }
    if (path === "repos/wing/reflog") {
      return json([{ id: 1, reference: "refs/heads/study", operation: "commit", actor: "asha", old_snapshot: ROOT, new_snapshot: MIDDLE, timestamp: "2026-03-02T10:00:00Z" }]);
    }
    if (path === "repos/wing/merges") return json({ branches: pending ? ["study"] : [] });
    if (path === "repos/wing/merge") {
      return json(pending && url.searchParams.get("branch") === "study"
        ? { status: "conflict", pending: true, source_branch: "main", parent: MIDDLE, source: HEAD, conflicts: [{ path: "params/wing.yaml", kind: "text" }] }
        : { status: "none", pending: false, conflicts: [] });
    }
    return json({ detail: "Unexpected test request" }, 404);
  });
  return requests;
}

async function open(page: Page, path: string) {
  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Projects" })).toBeVisible();
  await page.evaluate((next) => {
    history.pushState({}, "", next);
    dispatchEvent(new PopStateEvent("popstate"));
  }, path);
}

const branchRow = (page: Page, name: string) =>
  page.getByRole("grid", { name: "Branches" }).getByRole("row").filter({ has: page.getByRole("link", { name, exact: true }) });
const item = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true });
const lastSegment = (page: Page) => decodeURIComponent(new URL(page.url()).pathname.split("/").at(-1)!);

test("branches come first and right-click renames and tags with the right bodies", async ({ page }) => {
  const requests = await mockRefs(page);
  await open(page, "/wing/branches");
  await expect(branchRow(page, "study")).toBeVisible();
  await expect(page.getByRole("heading", { level: 2 }).first()).toHaveText("Branches (3)");
  await expect(page.getByRole("grid", { name: "Branches" }).getByRole("link").first()).toHaveText("main");

  await branchRow(page, "study").click({ button: "right" });
  await item(page, "Rename…").click();
  await page.getByRole("dialog").getByLabel("New name").fill(" slots ");
  await page.getByRole("dialog").getByRole("button", { name: "Rename" }).click();
  await expect(page.getByRole("status")).toHaveText("Renamed study to slots.");

  await branchRow(page, "study").click({ button: "right" });
  await item(page, "Create tag here…").click();
  await page.getByRole("dialog").getByLabel("Name").fill("slots-v1");
  await page.getByRole("dialog").getByLabel("Message").fill("Slots");
  await page.getByRole("dialog").getByRole("button", { name: "Add tag" }).click();
  await expect(page.getByRole("dialog")).toHaveCount(0);

  expect(requests).toEqual([
    { method: "POST", path: "repos/wing/branches/rename", body: { old: "study", new: "slots" } },
    { method: "POST", path: "repos/wing/tags", body: { name: "slots-v1", revision: "study", message: "Slots" } },
  ]);
});

test("delete confirms and reports the server's refusal without forcing", async ({ page }) => {
  const requests = await mockRefs(page);
  await open(page, "/wing/branches");
  await page.getByRole("button", { name: "Actions for study", exact: true }).click();
  await item(page, "Delete…").click();
  await page.getByRole("dialog", { name: "Delete branch" }).getByRole("button", { name: "Delete" }).click();
  await expect(page.getByRole("alert")).toContainText("not fully merged");
  expect(requests).toEqual([{ method: "DELETE", path: "repos/wing/branches?name=study", body: null }]);
});

test("two selected commits compare with the older one as base", async ({ page }) => {
  await mockRefs(page);
  await open(page, "/wing/commits");
  const row = (message: string) => page.getByRole("row").filter({ hasText: message });
  await expect(page.getByRole("cell", { name: "Seed wing geometry" })).toBeVisible();
  await page.getByRole("button", { name: "Derivations" }).click();
  await row("Raise flap").getByRole("cell", { name: /Raise flap/ }).click();
  await row("Seed wing").getByRole("cell", { name: "Seed wing geometry" }).click({ modifiers: ["Control"] });
  await row("Seed wing").click({ button: "right" });
  await item(page, "Compare selected").click();
  await expect(page).toHaveURL(/\/compare\//);
  expect(lastSegment(page)).toBe(`${ROOT}...${HEAD}`);
});

test("history order can be restored and Enter opens the files", async ({ page }) => {
  await mockRefs(page);
  await open(page, "/wing/commits");
  const first = page.getByRole("grid", { name: "Commits" }).locator("tbody tr").first();
  await expect(first).toContainText("Raise flap");
  await page.getByRole("button", { name: "Derivations" }).click();
  await expect(first).toContainText("Seed wing");
  await page.getByRole("button", { name: "History order" }).click();
  await expect(first).toContainText("Raise flap");
  await first.focus();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(new RegExp(`/wing/tree/${HEAD}$`));
});

test("a writer who is not an administrator cannot change main or others' locks", async ({ page }) => {
  await mockRefs(page, { role: "write", mode: "server" });
  await open(page, "/wing/branches");
  await branchRow(page, "main").click({ button: "right" });
  await expect(item(page, "Create tag here…")).toBeVisible();
  await expect(item(page, "Rename…")).toHaveCount(0);
  await expect(item(page, "Delete…")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Actions for tag design-v2" }).click();
  await expect(item(page, "Delete…")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Actions for lock cad/rear_wing_endplate_assembly.step" }).click();
  await expect(item(page, "Copy path")).toBeVisible();
  await expect(item(page, "Unlock")).toHaveCount(0);
});

test("the keyboard opens the menu and renames", async ({ page }) => {
  await mockRefs(page);
  await open(page, "/wing/branches");
  const row = branchRow(page, "study");
  await row.focus();
  await page.keyboard.press("Shift+F10");
  await expect(item(page, "Open files")).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(row).toBeFocused();
  await page.keyboard.press("F2");
  await expect(page.getByRole("dialog", { name: "Rename study" })).toBeVisible();
});

test("a pending merge sits at the top and blocks rename and delete", async ({ page }) => {
  await mockRefs(page, { pending: true });
  await open(page, "/wing/branches");
  await expect(page.getByRole("heading", { name: "Resolve merge conflicts" })).toBeVisible();
  await expect(page.getByRole("heading", { level: 2 }).first()).toHaveText("Pending merge into study from main");
  await branchRow(page, "study").click({ button: "right" });
  await expect(item(page, "Delete…")).toHaveAttribute("aria-disabled", "true");
  await expect(item(page, "Rename…")).toHaveAttribute("aria-disabled", "true");
});
