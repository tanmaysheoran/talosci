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

test("local project actions distinguish registration removal from irreversible deletion", async ({ page }) => {
  const mock = await mockWorkbench(page);
  const missing = page.locator(".project-card").filter({ has: page.getByRole("link", { name: "Missing case" }) });

  await expect(missing.getByRole("button", { name: "Remove from Workbench" })).toBeEnabled();
  await expect(missing.getByRole("button", { name: "Delete project and files" })).toBeDisabled();
  await missing.getByRole("button", { name: "Remove from Workbench" }).click();
  const removeDialog = page.getByRole("dialog", { name: "Remove project from Workbench" });
  await expect(removeDialog).toContainText("folder no longer exists");
  await expect(removeDialog).toContainText("/home/tanmay/design work/deleted-case");
  await removeDialog.getByRole("button", { name: "Cancel" }).click();
  await expect(removeDialog).toHaveCount(0);

  await missing.getByRole("button", { name: "Remove from Workbench" }).click();
  await page.getByRole("dialog", { name: "Remove project from Workbench" })
    .getByRole("button", { name: "Remove from Workbench" }).click();
  await expect(page.getByRole("link", { name: "Missing case" })).toHaveCount(0);
  expect(mock.actions[0]).toEqual({ id: "missing-case", body: { action: "remove" } });
  expect(mock.refreshCount()).toBeGreaterThan(1);

  const jumpSearch = page.getByRole("searchbox", { name: "Search projects" });
  await jumpSearch.fill("Missing case");
  await expect(page.getByRole("listbox", { name: "Matching projects" })).toHaveCount(0);

  const wing = page.locator(".project-card").filter({ has: page.getByRole("link", { name: "Wing rig" }) });
  await wing.getByRole("button", { name: "Delete project and files" }).click();
  const deleteDialog = page.getByRole("dialog", { name: "Delete project and files" });
  await expect(deleteDialog).toContainText("including untracked files");
  await expect(deleteDialog).toContainText("all Talos history");
  await expect(deleteDialog).toContainText("/home/tanmay/design work/wing-rig");
  const confirm = deleteDialog.getByRole("button", { name: "Delete project and files" });
  await deleteDialog.getByLabel("Type project name to confirm").fill("Wing rig ");
  await expect(confirm).toBeDisabled();
  await deleteDialog.getByRole("button", { name: "Cancel" }).click();
  await expect(deleteDialog).toHaveCount(0);

  await wing.getByRole("button", { name: "Delete project and files" }).click();
  const retryDialog = page.getByRole("dialog", { name: "Delete project and files" });
  await retryDialog.getByLabel("Type project name to confirm").fill("Wing rig");
  await retryDialog.getByRole("button", { name: "Delete project and files" }).click();
  await expect(page.getByRole("heading", { name: "No projects yet" })).toBeVisible();
  expect(mock.actions[1]).toEqual({
    id: "wing-rig",
    body: { action: "delete", confirm_name: "Wing rig", delete_token: "fixture-delete-token" },
  });
  await jumpSearch.fill("Wing rig");
  await expect(page.getByRole("listbox", { name: "Matching projects" })).toHaveCount(0);
});

test("a failed local deletion stays registered and reports the server error", async ({ page }) => {
  const mock = await mockWorkbench(page);
  mock.failAction();
  const wing = page.locator(".project-card").filter({ has: page.getByRole("link", { name: "Wing rig" }) });
  await wing.getByRole("button", { name: "Delete project and files" }).click();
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
    await expect(page.getByRole("button", { name: "Remove from Workbench" })).toHaveCount(0);
    await expect(page.getByRole("button", { name: "Delete project and files" })).toHaveCount(0);
  });
}
