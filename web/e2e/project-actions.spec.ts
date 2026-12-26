import { expect, test, type Page, type Route } from "@playwright/test";

const projectRows = [
  {
    id: "wing-rig",
    name: "Wing rig",
    path: "/home/tanmay/design work/wing-rig",
    delete_token: "fixture-delete-token",
  },
  {
    id: "missing-case",
    name: "Missing case",
    path: "/home/tanmay/design work/deleted-case",
    error: "Folder not found",
  },
];

async function mockWorkbench(page: Page, mode: "local" | "standalone" | "server" | "demo" = "local") {
  let projects = projectRows.map((project) => ({ ...project }));
  const actions: { id: string; body: Record<string, unknown> }[] = [];
  let failNextAction = false;
  let projectRefreshes = 0;

  await page.route("**/api/**", async (route: Route) => {
    const request = route.request();
    const url = new URL(request.url());
    if (url.pathname === "/api/health") {
      await route.fulfill({ json: { ok: true } });
    } else if (url.pathname === "/api/session") {
      await route.fulfill({ json: { user: { username: "local", admin: true }, mode: "local" } });
    } else if (url.pathname === "/api/plugins") {
      await route.fulfill({ json: { plugins: [] } });
    } else if (url.pathname === "/api/projects" && request.method() === "GET") {
      projectRefreshes += 1;
      await route.fulfill({ json: { projects, default: projects[0]?.id ?? null, mode } });
    } else if (url.pathname.startsWith("/api/projects/") && request.method() === "DELETE") {
      const id = decodeURIComponent(url.pathname.split("/").at(-1)!);
      const body = request.postDataJSON() as Record<string, unknown>;
      actions.push({ id, body });
      if (failNextAction) {
        failNextAction = false;
        await route.fulfill({ status: 500, json: { error: "Filesystem refused deletion" } });
      } else {
        projects = projects.filter((project) => project.id !== id);
        await route.fulfill({ json: { id, action: body.action } });
      }
    } else {
      await route.fulfill({ status: 404, json: { error: "Unexpected test request" } });
    }
  });

  await page.goto("/");
  await expect(page.getByRole("heading", { name: "Projects" })).toBeVisible();
  return {
    actions,
    failAction: () => { failNextAction = true; },
    refreshCount: () => projectRefreshes,
  };
}

const projectRow = (page: Page, name: string) =>
  page.getByRole("grid", { name: "Projects" }).getByRole("row").filter({ has: page.getByRole("link", { name }) });
const menuItem = (page: Page, name: string) => page.getByRole("menuitem", { name });

async function chooseAction(page: Page, project: string, action: string) {
  await page.getByRole("button", { name: `Actions for ${project}` }).click();
  await menuItem(page, action).click();
}

test("local project actions distinguish registration removal from irreversible deletion", async ({ page }) => {
  const mock = await mockWorkbench(page);
  await expect(page.getByRole("button", { name: /Remove from Workbench|Delete project and files/ })).toHaveCount(0);
  await projectRow(page, "Missing case").click({ button: "right" });
  await expect(menuItem(page, "Remove from Workbench…")).not.toHaveAttribute("aria-disabled", "true");
  await expect(menuItem(page, "Delete project and files…")).toHaveAttribute("aria-disabled", "true");
  await expect(menuItem(page, "Delete project and files…"))
    .toHaveAttribute("aria-description", "Only available for accessible local folders on supported systems.");
  await menuItem(page, "Delete project and files…").click({ force: true });
  await expect(page.getByRole("dialog")).toHaveCount(0);
  await menuItem(page, "Remove from Workbench…").click();
  const removeDialog = page.getByRole("dialog", { name: "Remove project from Workbench" });
  await expect(removeDialog).toContainText("folder no longer exists");
  await expect(removeDialog).toContainText("/home/tanmay/design work/deleted-case");
  await removeDialog.getByRole("button", { name: "Cancel" }).click();
  await expect(removeDialog).toHaveCount(0);

  await chooseAction(page, "Missing case", "Remove from Workbench…");
  await page.getByRole("dialog", { name: "Remove project from Workbench" })
    .getByRole("button", { name: "Remove from Workbench" }).click();
  await expect(page.getByRole("link", { name: "Missing case" })).toHaveCount(0);
  expect(mock.actions[0]).toEqual({ id: "missing-case", body: { action: "remove" } });
  expect(mock.refreshCount()).toBeGreaterThan(1);

  const jumpSearch = page.getByRole("combobox", { name: "Jump to" });
  await jumpSearch.fill("Wing rig");
  await expect(page.getByRole("option", { name: "Wing rig" })).toBeVisible();
  await jumpSearch.fill("Missing case");
  await expect(page.getByRole("option", { name: "Missing case" })).toHaveCount(0);
  await jumpSearch.press("Escape");
  await jumpSearch.blur();

  await chooseAction(page, "Wing rig", "Delete project and files…");
  const deleteDialog = page.getByRole("dialog", { name: "Delete project and files" });
  await expect(deleteDialog).toContainText("including untracked files");
  await expect(deleteDialog).toContainText("all Talos history");
  await expect(deleteDialog).toContainText("/home/tanmay/design work/wing-rig");
  const confirm = deleteDialog.getByRole("button", { name: "Delete project and files" });
  await deleteDialog.getByLabel("Type project name to confirm").fill("Wing rig ");
  await expect(confirm).toBeDisabled();
  await deleteDialog.getByRole("button", { name: "Cancel" }).click();
  await expect(deleteDialog).toHaveCount(0);

  await chooseAction(page, "Wing rig", "Delete project and files…");
  const retryDialog = page.getByRole("dialog", { name: "Delete project and files" });
  await retryDialog.getByLabel("Type project name to confirm").fill("Wing rig");
  await retryDialog.getByRole("button", { name: "Delete project and files" }).click();
  await expect(page.getByRole("heading", { name: "No projects yet" })).toBeVisible();
  expect(mock.actions[1]).toEqual({
    id: "wing-rig",
    body: { action: "delete", confirm_name: "Wing rig", delete_token: "fixture-delete-token" },
  });
  await jumpSearch.fill("Wing rig");
  await expect(page.getByRole("option", { name: "Wing rig" })).toHaveCount(0);
});

test("a failed local deletion stays registered and reports the server error", async ({ page }) => {
  const mock = await mockWorkbench(page);
  mock.failAction();
  await chooseAction(page, "Wing rig", "Delete project and files…");
  const dialog = page.getByRole("dialog", { name: "Delete project and files" });
  await dialog.getByLabel("Type project name to confirm").fill("Wing rig");
  await dialog.getByRole("button", { name: "Delete project and files" }).click();
  await expect(dialog.getByRole("alert")).toContainText("Request failed (500)");
  await expect(page.getByRole("link", { name: "Wing rig" })).toBeVisible();
  await dialog.getByRole("button", { name: "Cancel" }).click();
  await expect(dialog).toHaveCount(0);
});

for (const mode of ["standalone", "server", "demo"] as const) {
  test(`project file actions are hidden in ${mode} mode`, async ({ page }) => {
    await mockWorkbench(page, mode);
    await page.getByRole("button", { name: "Actions for Wing rig" }).click();
    await expect(menuItem(page, "Open in new tab")).toBeVisible();
    await expect(menuItem(page, "Remove from Workbench…")).toHaveCount(0);
    await expect(menuItem(page, "Delete project and files…")).toHaveCount(0);
  });
}
