import { expect, type Page } from "@playwright/test";

export function workspaceTabs(page: Page) {
  return page.getByRole("navigation", { name: "Workspace tabs" });
}

export async function selectView(page: Page, title: string) {
  const tab = workspaceTabs(page).getByRole("button", { name: title, exact: true });
  await tab.click();
  await expect(tab).toHaveAttribute("aria-pressed", "true");
}
