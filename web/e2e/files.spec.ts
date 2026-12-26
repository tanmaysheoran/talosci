import { expect, test, type Locator, type Page } from "@playwright/test";
import { BASE_SHA, HEAD_SHA, mockRepoRoutes, reviewSnapshots, reviewStatus } from "./reviewFixtures";

interface Entry { path: string; artifact_id: string; mode: string }
interface Change { path: string; text: string | null; source?: string }

const NEXT_SHA = "c".repeat(64);
const HASH = "d".repeat(64);
const PATHS = [
  "README.md", "notes.txt", "talos.yaml", "cad/a.stl", "cad/part10.stl", "cad/part2.stl", "cad/held.step",
  "cad/old/rib.step", "geometry/duct.FCStd", "params/wing.yaml",
];
const sizeOf = (path: string) => path.length * 1000;

interface Options {
  role?: "read" | "write" | "admin";
  admin?: boolean;
  paths?: string[];
  links?: string[];
  locks?: { path: string; owner: string }[];
  slowSizes?: Promise<void>;
  conflict?: boolean;
  unborn?: boolean;
}

async function openRepo(page: Page, url: string, options: Options = {}) {
  const { role = "write", admin = false, paths = PATHS, links = [], slowSizes } = options;
  let entries: Entry[] = paths.map((path) => ({
    path, artifact_id: `id-${path}`, mode: links.includes(path) ? "120000" : "0644",
  }));
  const before = entries;
  let locks = (options.locks ?? []).map((lock) => ({ ...lock, branch: "topic", reason: "" }));
  let tip = HEAD_SHA;
  let unborn = options.unborn ?? false;
  const commits: Record<string, unknown>[] = [];
  const downloads: string[] = [];
  const withTip = <T extends { branches: { name: string; target: string }[] }>(payload: T): T => ({
    ...payload,
    branches: payload.branches.map((branch) => (branch.name === "topic" ? { ...branch, target: tip } : branch)),
  });

  await mockRepoRoutes(page, {
    handleOperation: async (route, { searchParams }, operation) => {
      const request = route.request();
      if (operation === "status") {
        const status = withTip(reviewStatus());
        await route.fulfill({ json: { ...status, status: { ...status.status, head_snapshot: unborn ? null : tip, locks } } });
      } else if (operation === "snapshots") {
        await route.fulfill({ json: withTip(reviewSnapshots()) });
      } else if (operation === "tree") {
        const rev = searchParams.get("rev")!;
        const snapshot = rev === "topic" ? tip : rev === "main" ? BASE_SHA : rev;
        const listed = snapshot === tip ? entries : before;
        const sizes = searchParams.get("sizes") === "true";
        if (sizes) await slowSizes;
        await route.fulfill({
          json: {
            rev: unborn ? null : snapshot,
            entries: sizes ? listed.map((entry) => ({ ...entry, size_bytes: sizeOf(entry.artifact_id) })) : listed,
          },
        });
      } else if (operation === "commits" && request.method() === "POST") {
        const body = request.postDataJSON() as { changes: Change[] };
        commits.push(body);
        if (options.conflict) {
          await route.fulfill({ status: 409, json: { detail: "Branch moved since the selected snapshot. Refresh and try again." } });
          return true;
        }
        const added = body.changes.filter(({ source, text }) => source || text !== null)
          .map(({ path, source }) => ({
            ...(entries.find((entry) => entry.path === source) ?? { artifact_id: `id-${path}`, mode: "0644" }), path,
          }));
        const gone = new Set(body.changes.filter(({ source, text }) => !source && text === null).map(({ path }) => path));
        entries = [...entries.filter(({ path }) => !gone.has(path)), ...added];
        tip = NEXT_SHA;
        unborn = false;
        await route.fulfill({ status: 201, json: { snapshot_id: NEXT_SHA, branch: "topic" } });
      } else if (operation === "locks") {
        const path = request.method() === "DELETE"
          ? searchParams.get("path")!
          : (request.postDataJSON() as { path: string }).path;
        locks = request.method() === "DELETE"
          ? locks.filter((lock) => lock.path !== path)
          : [...locks, { path, owner: "ada", branch: "topic", reason: "" }];
        await route.fulfill({ json: { ok: true } });
      } else if (operation === "formats/inspect") {
        await route.fulfill({
          json: {
            schema: "talos.inspection.v1", snapshot: searchParams.get("rev"), path: searchParams.get("path"), content_hash: HASH,
            size_bytes: 1, format_id: null, format_version: null, confidence: "none", status: "unsupported", reader: null,
            units: { length: null }, candidates: [], warnings: [], metadata: {}, references: [],
          },
        });
      } else if (operation === "file") {
        await route.fulfill({
          body: "sample\n",
          headers: { "X-Talos-Kind": "text", "X-Talos-Revision": tip, "Content-Disposition": "attachment" },
        });
      } else return false;
      return true;
    },
  });
  await page.route("**/api/session", (route) => route.fulfill({
    json: { user: { username: "ada", admin }, mode: "server" },
  }));
  await page.route("**/api/projects**", (route) => route.fulfill({
    json: { projects: [{ id: "wing", name: "wing", role }], default: "wing", mode: "server" },
  }));
  await page.route(/\/wing\/tree\//, async (route) => {
    if (route.request().resourceType() !== "document") return route.fallback();
    const response = await route.fetch({ url: new URL("/", route.request().url()).href });
    return route.fulfill({ response, body: (await response.text()).replace("<head>", '<head><base href="/" />') });
  });
  page.on("download", (download) => downloads.push(new URL(download.url()).searchParams.get("path")!));
  await page.goto(url);
  return { commits, downloads, lockPaths: () => locks.map(({ path }) => path) };
}

const row = (page: Page, path: string) => page.locator(`[data-row-id="${path}"]`);
const size = (page: Page, path: string) => row(page, path).locator(".col-size");
const menu = (page: Page) => page.getByRole("menu");
const item = (page: Page, name: string) => page.getByRole("menuitem", { name, exact: true });
const order = (page: Page) => page.locator("[data-row-id]").evaluateAll((rows) =>
  rows.map((element) => (element as HTMLElement).dataset.rowId));
const labels = (page: Page) => menu(page).locator(".menu-label").allTextContents();
const status = (page: Page) => page.getByRole("status").filter({ hasText: /./ }).last();
const rightClick = (target: Locator) => target.locator(".col-size").click({ button: "right" });

async function clipboard(page: Page) {
  return page.evaluate(() => (window as unknown as { copied: string }).copied);
}

test.beforeEach(async ({ page }) => {
  await page.addInitScript(() => {
    Object.defineProperty(navigator, "clipboard", {
      value: { writeText: async (text: string) => { (window as unknown as { copied: string }).copied = text; } },
    });
  });
});

test("shows names before sizes and sorts with folders first", async ({ page }) => {
  let release = () => {};
  const slowSizes = new Promise<void>((resolve) => { release = resolve; });
  await openRepo(page, "/wing/tree/topic/cad", { slowSizes });
  await expect(row(page, "cad/a.stl")).toBeVisible();
  await expect(size(page, "cad/a.stl")).toHaveText("");
  release();
  await expect(size(page, "cad/a.stl")).toHaveText("11.7 KB");
  await expect(size(page, "cad/old")).toHaveText("18.6 KB");
  expect(await order(page)).toEqual(["cad/old", "cad/a.stl", "cad/held.step", "cad/part2.stl", "cad/part10.stl"]);

  await page.getByRole("button", { name: "Size" }).click();
  await page.getByRole("button", { name: "Size" }).click();
  await expect(page.getByRole("columnheader", { name: "Size" })).toHaveAttribute("aria-sort", "descending");
  const bySize = ["cad/old", "cad/part10.stl", "cad/held.step", "cad/part2.stl", "cad/a.stl"];
  await expect.poll(() => order(page)).toEqual(bySize);
  await page.reload();
  await expect(page.getByRole("columnheader", { name: "Size" })).toHaveAttribute("aria-sort", "descending");
  await expect.poll(() => order(page)).toEqual(bySize);
});

test("right-click opens the file menu in a fixed order and copies", async ({ page }) => {
  await openRepo(page, "/wing/tree/topic/cad");
  await rightClick(row(page, "cad/a.stl"));
  expect(await labels(page)).toEqual([
    "Open", "Open in new tab", "Copy path", "Copy link", "Copy snapshot link", "Copy content hash", "History", "Compare with…",
    "Download", "Lock", "Rename or move…", "Duplicate…", "Delete…",
  ]);
  await item(page, "Copy path").click();
  await expect(status(page)).toHaveText("Copied path.");
  expect(await clipboard(page)).toBe("cad/a.stl");

  await page.getByRole("button", { name: "Actions for a.stl" }).click();
  await item(page, "Copy link").click();
  await expect.poll(() => clipboard(page)).toMatch(/\/wing\/blob\/topic\/cad\/a\.stl$/);
  await rightClick(row(page, "cad/a.stl"));
  await item(page, "Copy snapshot link").click();
  await expect.poll(() => clipboard(page)).toMatch(new RegExp(`/wing/blob/${HEAD_SHA}/cad/a\\.stl$`));
  await rightClick(row(page, "cad/a.stl"));
  await item(page, "Copy content hash").click();
  await expect.poll(() => clipboard(page)).toBe(HASH);

  await rightClick(row(page, "cad/old"));
  expect(await labels(page)).toEqual([
    "Open", "Copy path", "Copy link", "Upload here…", "New file here…", "Rename or move…", "Delete…",
  ]);
  await item(page, "New file here…").click();
  await expect(page.getByRole("dialog", { name: "Create new file" }).getByLabel("File path")).toHaveValue("cad/old/");
});

test("renames a file with one commit and links the new snapshot", async ({ page }) => {
  const { commits } = await openRepo(page, "/wing/tree/topic/cad");
  await rightClick(row(page, "cad/a.stl"));
  await item(page, "Rename or move…").click();
  const dialog = page.getByRole("dialog", { name: "Rename or move" });
  const path = dialog.getByLabel("Path");
  await expect(path).toBeFocused();
  expect(await path.evaluate((input: HTMLInputElement) => input.value.slice(input.selectionStart!, input.selectionEnd!))).toBe("a");
  await page.keyboard.type("b");
  await expect(dialog.getByLabel("Commit message")).toHaveValue("Rename cad/a.stl to cad/b.stl");
  await path.fill("cad/part2.stl");
  await dialog.getByRole("button", { name: "Rename" }).click();
  await expect(dialog.getByRole("alert")).toHaveText("cad/part2.stl already exists.");
  expect(commits).toHaveLength(0);
  await path.fill("cad/b.stl");
  await path.press("Enter");
  await expect(dialog).toHaveCount(0);
  expect(commits).toEqual([{
    branch: "topic",
    parent: HEAD_SHA,
    message: "Rename cad/a.stl to cad/b.stl",
    changes: [{ path: "cad/b.stl", text: null, source: "cad/a.stl" }, { path: "cad/a.stl", text: null }],
  }]);
  await expect(row(page, "cad/b.stl")).toBeVisible();
  await expect(row(page, "cad/a.stl")).toHaveCount(0);
  await expect(status(page)).toContainText("Renamed to cad/b.stl. Snapshot cccccccc.");
  await page.getByRole("button", { name: "Open snapshot" }).click();
  await expect(page).toHaveURL(new RegExp(`/wing/tree/${NEXT_SHA}/cad$`));
});

test("a stale branch keeps the dialog open with the reason", async ({ page }) => {
  await openRepo(page, "/wing/tree/topic", { conflict: true });
  await rightClick(row(page, "notes.txt"));
  await item(page, "Delete…").click();
  const dialog = page.getByRole("dialog", { name: "Delete 1 file" });
  await dialog.getByRole("button", { name: "Delete" }).click();
  await expect(dialog.getByRole("alert")).toContainText("Branch moved");
  await expect(row(page, "notes.txt")).toBeVisible();
});

test("selects several files, then moves and deletes them together", async ({ page }) => {
  const { commits } = await openRepo(page, "/wing/tree/topic/cad");
  await size(page, "cad/a.stl").click();
  await size(page, "cad/part2.stl").click({ modifiers: ["Shift"] });
  await expect(page.locator('[data-row-id][aria-selected="true"]')).toHaveCount(3);
  await size(page, "cad/held.step").click({ modifiers: ["ControlOrMeta"] });
  await rightClick(row(page, "cad/part2.stl"));
  expect(await labels(page)).toEqual([
    "Copy 2 paths", "Copy as table", "Download 2 files", "Lock 2 files", "Move 2 files to folder…", "Delete 2 files…",
  ]);
  await item(page, "Move 2 files to folder…").click();
  const move = page.getByRole("dialog", { name: "Move 2 files" });
  await move.getByLabel("Folder").fill("geometry");
  await expect(move.getByLabel("Commit message")).toHaveValue("Move 2 files to geometry");
  await move.getByRole("button", { name: "Move" }).click();
  await expect(row(page, "cad/a.stl")).toHaveCount(0);
  expect((commits[0] as { changes: Change[] }).changes).toEqual([
    { path: "geometry/a.stl", text: null, source: "cad/a.stl" },
    { path: "geometry/part2.stl", text: null, source: "cad/part2.stl" },
    { path: "cad/a.stl", text: null },
    { path: "cad/part2.stl", text: null },
  ]);

  await size(page, "cad/old").click();
  await page.keyboard.press("ControlOrMeta+a");
  await page.keyboard.press("Delete");
  const remove = page.getByRole("dialog", { name: "Delete 3 files" });
  await expect(remove.getByRole("listitem")).toHaveText(["cad/old/rib.step", "cad/held.step", "cad/part10.stl"]);
  await expect(remove.getByRole("button", { name: "Cancel" })).toBeFocused();
  await remove.getByRole("button", { name: "Delete" }).click();
  await expect(page).toHaveURL(/\/wing\/tree\/topic$/);
  await expect(row(page, "cad")).toHaveCount(0);
  await expect(row(page, "geometry")).toBeVisible();
  expect(commits[1]).toMatchObject({ parent: NEXT_SHA, message: "Delete 3 items" });
});

test("filters the whole snapshot by path and caps the rows", async ({ page }) => {
  const many = Array.from({ length: 10_000 }, (_, n) => `runs/case${n % 40}/part${n}.stl`);
  await openRepo(page, "/wing/tree/topic/cad", { paths: [...PATHS, ...many] });
  await expect(row(page, "cad/a.stl")).toBeVisible();
  await page.keyboard.press("/");
  const filter = page.getByRole("searchbox", { name: "Filter files" });
  await expect(filter).toBeFocused();
  await filter.fill("part2.stl");
  await expect(page.locator("[data-row-id]").first()).toHaveAttribute("data-row-id", "cad/part2.stl");
  await expect(page.getByRole("link", { name: "../runs/case2/part2.stl", exact: true })).toBeVisible();

  const started = Date.now();
  await filter.fill("part");
  await expect(page.getByText("9,802 more match")).toBeVisible();
  expect(Date.now() - started).toBeLessThan(2_000);
  await expect(page.locator("[data-row-id]")).toHaveCount(200);
  await page.getByRole("button", { name: "Show 200 more" }).click();
  await expect(page.locator("[data-row-id]")).toHaveCount(400);
  await filter.fill("nothing-like-this");
  await expect(page.getByText("No files match.")).toBeVisible();
  await filter.press("Escape");
  await expect(filter).toHaveValue("");
  expect(await order(page)).toHaveLength(5);

  await filter.fill("rib");
  await filter.press("Enter");
  await expect(page).toHaveURL(/\/wing\/blob\/topic\/cad\/old\/rib\.step$/);
});

test("a huge folder renders in steps", async ({ page }) => {
  await openRepo(page, "/wing/tree/topic", { paths: Array.from({ length: 10_000 }, (_, n) => `part${n}.stl`) });
  await expect(page.locator("[data-row-id]")).toHaveCount(500);
  await expect(page.getByText("9,500 more not shown")).toBeVisible();
  await page.getByRole("button", { name: "Show 500 more" }).click();
  await expect(page.locator("[data-row-id]")).toHaveCount(1000);
});

test("is driven from the keyboard", async ({ page }) => {
  await openRepo(page, "/wing/tree/topic");
  await row(page, "cad").focus();
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/wing\/tree\/topic\/cad$/);
  await expect(row(page, "cad/old")).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await page.keyboard.press("Shift+ArrowDown");
  await page.keyboard.press("ControlOrMeta+c");
  await expect.poll(() => clipboard(page)).toBe("cad/a.stl\ncad/held.step");
  await page.keyboard.press("F2");
  await expect(page.getByRole("dialog", { name: "Move 2 files" })).toBeVisible();
  await page.keyboard.press("Escape");
  await expect(row(page, "cad/held.step")).toBeFocused();
  await page.keyboard.press("Shift+F10");
  await expect(menu(page)).toBeVisible();
  await page.keyboard.press("Escape");
  await page.keyboard.press("Backspace");
  await expect(page).toHaveURL(/\/wing\/tree\/topic$/);
  await expect(row(page, "cad")).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(row(page, "cad/old")).toBeFocused();
  await page.keyboard.press("Alt+ArrowUp");
  await expect(page).toHaveURL(/\/wing\/tree\/topic$/);
});

test("the panel menu adds files and selects all", async ({ page }) => {
  await openRepo(page, "/wing/tree/topic/cad");
  await page.getByRole("button", { name: "Folder actions" }).click();
  expect(await labels(page)).toEqual(["New file…", "Upload files…", "Upload folder…", "Copy folder path", "Select all"]);
  await item(page, "Select all").click();
  await expect(page.locator('[data-row-id][aria-selected="true"]')).toHaveCount(5);
  await page.locator("tbody tr").first().click({ button: "right", position: { x: 500, y: 10 } });
  await item(page, "Copy folder path").click();
  await expect.poll(() => clipboard(page)).toBe("cad");
});

test("readers copy and download but see no changes", async ({ page }) => {
  const { downloads } = await openRepo(page, "/wing/tree/topic/cad", { role: "read" });
  await expect(page.getByRole("button", { name: "Add file" })).toHaveCount(0);
  await rightClick(row(page, "cad/a.stl"));
  expect(await labels(page)).toEqual([
    "Open", "Open in new tab", "Copy path", "Copy link", "Copy snapshot link", "Copy content hash", "History", "Compare with…", "Download",
  ]);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Delete");
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await size(page, "cad/a.stl").click();
  await size(page, "cad/part2.stl").click({ modifiers: ["Shift"] });
  await rightClick(row(page, "cad/a.stl"));
  await item(page, "Download 3 files").click();
  await expect.poll(() => downloads).toEqual(["cad/a.stl", "cad/held.step", "cad/part2.stl"]);
});

test("old snapshots and protected branches say why changes are off", async ({ page }) => {
  await openRepo(page, `/wing/tree/${BASE_SHA}/cad`);
  await rightClick(row(page, "cad/a.stl"));
  await expect(item(page, "Rename or move…")).toHaveAttribute("aria-description", "Switch to a branch tip to change files.");
  await expect(item(page, "Delete…")).toHaveAttribute("aria-disabled", "true");
  await expect(item(page, "Lock")).toHaveCount(0);
  await expect(item(page, "Duplicate…")).toHaveCount(0);
  await expect(item(page, "Copy snapshot link")).toHaveCount(0);
  await page.keyboard.press("Escape");
  await page.keyboard.press("Delete");
  await expect(page.getByRole("alert")).toHaveText(/Switch to a branch tip/);

  await page.goto("/wing/tree/main/cad");
  await rightClick(row(page, "cad/a.stl"));
  await expect(item(page, "Delete…")).toHaveAttribute("aria-description", "Only project admins can change main.");
  await expect(page.getByRole("button", { name: "Add file" })).toHaveCount(0);
});

test("locks from the row and shows who holds a file", async ({ page }) => {
  const { lockPaths } = await openRepo(page, "/wing/tree/topic/cad", {
    locks: [{ path: "cad/held.step", owner: "bob" }], links: ["cad/part2.stl"],
  });
  await expect(row(page, "cad/held.step")).toContainText("bob");
  await expect(page.getByRole("columnheader", { name: "Locked by" })).toBeVisible();
  await rightClick(row(page, "cad/held.step"));
  for (const name of ["Unlock", "Rename or move…", "Delete…"]) {
    await expect(item(page, name)).toHaveAttribute("aria-description", "Locked by bob.");
  }
  await page.keyboard.press("Escape");
  await rightClick(row(page, "cad/part2.stl"));
  await expect(item(page, "Rename or move…")).toHaveAttribute("aria-description", "Symbolic links can't be changed here.");
  await page.keyboard.press("Escape");
  await rightClick(row(page, "cad/a.stl"));
  await item(page, "Lock").click();
  await expect(status(page)).toHaveText("Locked cad/a.stl.");
  await expect(row(page, "cad/a.stl")).toContainText("ada");
  expect(lockPaths()).toContain("cad/a.stl");
});

test("dropping rows on a folder opens the move dialog and desktop files target the folder", async ({ page }) => {
  await openRepo(page, "/wing/tree/topic");
  await row(page, "notes.txt").locator(".col-size").dragTo(row(page, "geometry"));
  const move = page.getByRole("dialog", { name: "Move notes.txt" });
  await expect(move.getByLabel("Folder")).toHaveValue("geometry");
  await expect(move.getByLabel("Commit message")).toHaveValue("Move notes.txt to geometry");
  await move.getByRole("button", { name: "Cancel" }).click();

  const drop = (selector: string, type: string) => page.evaluate(([target, name]) => {
    const data = new DataTransfer();
    data.items.add(new File(["dropped\n"], "dropped.txt", { type: "text/plain" }));
    document.querySelector(target)!.dispatchEvent(new DragEvent(name, { dataTransfer: data, bubbles: true, cancelable: true }));
  }, [selector, type]);
  await drop('[data-row-id="cad"] td', "dragenter");
  await drop('[data-row-id="cad"] td', "dragover");
  await expect(page.getByRole("region", { name: "Drop files to upload" })).toHaveText("Upload to cad");
  await expect(row(page, "cad")).toHaveClass(/is-drop-target/);
  await drop('[data-row-id="cad"] td', "drop");
  const upload = page.getByRole("dialog", { name: "Upload files" });
  await expect(upload.getByLabel("Target directory (optional)")).toHaveValue("cad");
  await expect(upload.getByText("cad/dropped.txt", { exact: true })).toBeVisible();
  await upload.getByRole("button", { name: "Cancel" }).click();
  await drop("body", "drop");
  await expect(upload.getByLabel("Target directory (optional)")).toHaveValue("");
});

test("the file page has the same actions", async ({ page }) => {
  const { commits } = await openRepo(page, "/wing/blob/topic/notes.txt");
  await expect(page.locator(".cm-editor")).toBeVisible();
  await expect(page.getByRole("link", { name: "History" })).toBeVisible();
  await page.getByRole("button", { name: "File actions" }).click();
  expect(await labels(page)).toEqual([
    "Open in new tab", "Copy path", "Copy link", "Copy snapshot link", "Copy content hash", "History", "Download",
    "Lock", "Rename or move…", "Duplicate…", "Delete…",
  ]);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Edit", exact: true }).click();
  await page.locator(".cm-content").fill("changed\n");
  await page.getByRole("button", { name: "File actions" }).click();
  await expect(item(page, "Delete…")).toHaveAttribute("aria-description", "Commit or cancel your edit first.");
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Cancel edit" }).click();
  await page.getByRole("dialog").getByRole("button", { name: "Discard" }).click();

  await page.getByRole("button", { name: "File actions" }).click();
  await item(page, "Rename or move…").click();
  await page.keyboard.type("minutes");
  await page.keyboard.press("Enter");
  await expect(page).toHaveURL(/\/wing\/blob\/topic\/minutes\.txt$/);
  expect(commits).toHaveLength(1);
  await expect(page.locator(".cm-editor")).toBeVisible();
  await expect.poll(async () => {
    await page.keyboard.press("F2");
    return page.getByRole("dialog", { name: "Rename or move" }).isVisible();
  }).toBe(true);
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "File actions" }).click();
  await item(page, "Delete…").click();
  await page.getByRole("dialog", { name: "Delete 1 file" }).getByRole("button", { name: "Delete" }).click();
  await expect(page).toHaveURL(/\/wing\/tree\/topic$/);
  await expect(row(page, "minutes.txt")).toHaveCount(0);
});

test("compares an STL with another branch in the models view", async ({ page }) => {
  await openRepo(page, "/wing/tree/topic/cad");
  await rightClick(row(page, "cad/a.stl"));
  await item(page, "Compare with…").click();
  const dialog = page.getByRole("dialog", { name: "Compare with" });
  await dialog.getByLabel("Branch or snapshot").selectOption("main");
  await dialog.getByRole("button", { name: "Compare" }).click();
  await expect(page).toHaveURL(/\/wing\/compare\/main\.\.\.topic\?view=models&mesh=cad%2Fa\.stl$/);
});

test("an empty project offers to create its first file", async ({ page }) => {
  const { commits } = await openRepo(page, "/wing/tree/topic", { paths: [], unborn: true });
  await expect(page.getByText("This repository is empty")).toBeVisible();
  await page.getByRole("button", { name: "Create a file" }).click();
  const dialog = page.getByRole("dialog", { name: "Create new file" });
  await dialog.getByLabel("File path").fill("notes.txt");
  await dialog.getByLabel("Contents").fill("Initial geometry\n");
  await dialog.getByLabel("Commit message").fill("Seed notes");
  await dialog.getByRole("button", { name: "Commit file" }).click();
  await expect(page).toHaveURL(/\/wing\/blob\/topic\/notes\.txt$/);
  expect(commits).toMatchObject([{ parent: null, changes: [{ path: "notes.txt", text: "Initial geometry\n" }] }]);
  await page.goto("/wing/tree/topic");
  await expect(page.getByRole("link", { name: "notes.txt" })).toBeVisible();
  await page.getByLabel("Upload files input").setInputFiles([
    { name: "extra.txt", mimeType: "text/plain", buffer: Buffer.from("extra\n") },
  ]);
  const upload = page.getByRole("dialog", { name: "Upload files" });
  await expect(upload.getByRole("button", { name: "Commit upload" })).toBeEnabled();
  await upload.getByRole("button", { name: "Cancel" }).click();
  await page.evaluate(() => {
    const data = new DataTransfer();
    data.items.add(new File(["dropped\n"], "dropped.txt", { type: "text/plain" }));
    window.dispatchEvent(new DragEvent("drop", { dataTransfer: data, bubbles: true, cancelable: true }));
  });
  await expect(upload.getByText("dropped.txt").first()).toBeVisible();
});
