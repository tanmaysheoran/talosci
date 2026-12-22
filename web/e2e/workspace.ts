import { expect, type APIRequestContext, type Page } from "@playwright/test";

export function repoTabs(page: Page) {
  return page.getByRole("navigation", { name: "Repository sections" });
}

export async function selectRepoTab(page: Page, label: string) {
  const link = repoTabs(page).getByRole("link", { name: label, exact: true });
  await link.click();
  await expect(link).toHaveAttribute("aria-current", "page");
}

export async function selectCompareMode(page: Page, mode: "Review" | "Models" | "Replay" | "Report") {
  const tab = page.getByRole("tablist", { name: "Compare mode" }).getByRole("tab", { name: mode, exact: true });
  await tab.click();
  await expect(tab).toHaveAttribute("aria-selected", "true");
}

export async function installedPlugins(request: APIRequestContext, registryUrl: string) {
  const response = await request.get(registryUrl);
  const registry = response.ok()
    ? await response.json().catch(() => null) as { plugins?: { id: string }[]; templates?: string[] } | null
    : null;
  return {
    ids: new Set(registry?.plugins?.map(({ id }) => id)),
    templates: new Set(registry?.templates),
  };
}
