import { expect, test, type Page } from "@playwright/test";

test.skip(
  Boolean(process.env.TALOS_E2E_URL || process.env.TALOS_STANDALONE_E2E_URL),
  "These tests replace the server with recorded responses.",
);

const session = { user: { username: "ada", admin: true }, mode: "server" };
const lapsim = { id: "lapsim", js: "/api/plugins/lapsim/index.js", css: "/api/plugins/lapsim/style.css" };
const replayModule = `
const { React, useSession, humanizeCircuit } = globalThis.TalosWorkbench;
function ReplayViewer({ repo }) {
  const [laps, setLaps] = React.useState(0);
  const { client } = useSession();
  return React.createElement("section", { "aria-label": "Fixture replay", className: "fixture-replay" },
    React.createElement("button", { onClick: () => setLaps(laps + 1) }, "Laps " + laps),
    React.createElement("span", null, [repo, humanizeCircuit("f1_monza"), typeof client.diff].join(" ")));
}
export default { ReplayViewer };
`;

async function serve(page: Page, registry: object, { signedIn = true, module = replayModule } = {}) {
  const requests: string[] = [];
  let authenticated = signedIn;
  page.on("request", (request) => requests.push(request.url()));
  await page.route(/\/(new|wing\/.*)$/, async (route) => {
    if (route.request().resourceType() !== "document") return route.fallback();
    const response = await route.fetch({ url: new URL("/", route.request().url()).href });
    return route.fulfill({ response, body: (await response.text()).replace("<head>", '<head><base href="/" />') });
  });
  await page.route("**/api/**", async (route) => {
    const request = route.request();
    const { pathname } = new URL(request.url());
    if (pathname === "/api/health") return route.fulfill({ json: { ok: true } });
    if (pathname === "/api/auth/providers") return route.fulfill({ json: { providers: [] } });
    if (pathname === "/api/session" && request.method() === "POST") {
      authenticated = true;
      return route.fulfill({ json: session });
    }
    if (!authenticated) return route.fulfill({ status: 401, json: { detail: "Log in to continue." } });
    if (pathname === "/api/session") return route.fulfill({ json: session });
    if (pathname === "/api/projects") return route.fulfill({ json: { projects: [], default: null, mode: "server" } });
    if (pathname === "/api/plugins") return route.fulfill({ json: registry });
    if (pathname === lapsim.js) return route.fulfill({ contentType: "text/javascript", body: module });
    if (pathname === lapsim.css) {
      return route.fulfill({ contentType: "text/css", body: ".fixture-replay { outline: 3px solid red; }" });
    }
    return route.fulfill({ status: 404, json: { detail: "Not recorded." } });
  });
  return requests;
}

test("signing in discovers packaged views that share the host React", async ({ page }) => {
  const requests = await serve(page, { plugins: [lapsim], templates: ["f1-rear-wing", "fsae-rear-wing"] }, { signedIn: false });
  await page.goto("/");
  await expect(page.getByRole("button", { name: "Sign in" })).toBeVisible();
  expect(requests.filter((url) => url.includes("/api/plugins"))).toEqual([]);
  await page.getByLabel("Username").fill("ada");
  await page.getByLabel("Password").fill("correct horse");
  await page.getByRole("button", { name: "Sign in" }).click();
  await expect(page.getByRole("heading", { name: "Projects", exact: true })).toBeVisible();

  await page.getByRole("link", { name: "New project" }).click();
  await expect(page.getByLabel("Template").locator("option")).toHaveText([
    "Empty project (upload your own files)", "FSAE Rear Wing (fsae-rear-wing)", "F1 Rear Wing (f1-rear-wing)",
  ]);
  await expect(page.getByLabel("Template")).toHaveValue("");

  await page.goto("/wing/compare/main...topic?view=replay");
  const replay = page.getByRole("region", { name: "Fixture replay" });
  await expect(replay).toContainText("wing F1 Monza function");
  await replay.getByRole("button", { name: "Laps 0" }).click();
  await expect(replay.getByRole("button", { name: "Laps 1" })).toBeVisible();
  await expect(replay).toHaveCSS("outline-width", "3px");
  expect(await page.evaluate(() =>
    [...document.querySelectorAll('link[rel="stylesheet"]')].map((link) => (link as HTMLLinkElement).dataset.talosPlugin ?? "host"),
  )).toEqual(["lapsim", "host"]);
});

test("foreign, broken, and crashing plugins leave the Workbench usable", async ({ page }) => {
  const requests = await serve(page, {
    plugins: [
      lapsim,
      { id: "openfoam", js: "https://plugins.example/index.js", css: null },
      { id: "motorsport", js: "/api/plugins/motorsport/index.js", css: null },
    ],
    templates: [],
  }, { module: 'export default { ReplayViewer() { throw new Error("fixture crash"); } };' });
  await page.goto("/wing/compare/main...topic?view=replay");
  await expect(page.getByRole("alert").filter({ hasText: "fixture crash" })).toBeVisible();
  await page.getByRole("tab", { name: "Report", exact: true }).click();
  await expect(page.getByRole("group", { name: "Report format" })).toBeVisible();
  expect(requests.filter((url) => url.includes("plugins.example"))).toEqual([]);

  await page.goto("/new");
  await expect(page.getByLabel("Template").locator("option")).toHaveCount(1);
});

test("a host without Motorsport offers a neutral project form and checks names natively", async ({ page }) => {
  await serve(page, { plugins: [], templates: [] });
  await page.goto("/new");
  await expect(page.getByLabel("Template")).toBeEnabled();
  await expect(page.getByLabel("Template").locator("option")).toHaveText(["Empty project (upload your own files)"]);
  await expect(page.getByLabel("Regulation profile")).toHaveCount(0);
  expect(await page.locator("main").innerHTML()).not.toMatch(/fsae|formula|aero|wing|openfoam|\bf1\b/i);

  const name = page.getByLabel("Project name");
  const validity = () => name.evaluate((input: HTMLInputElement) => ({
    valid: input.validity.valid, mismatch: input.validity.patternMismatch,
  }));
  for (const accepted of ["bracket-v2.1_a", "b".repeat(64)]) {
    await name.fill(accepted);
    expect(await validity(), accepted).toEqual({ valid: true, mismatch: false });
  }
  for (const rejected of ["-bracket", "bracket/v2", "bracket v2", "b".repeat(65)]) {
    await name.fill(rejected);
    expect(await validity(), rejected).toEqual({ valid: false, mismatch: true });
  }
});

test("without OpenFOAM, saved outputs remain downloadable without fetching CFD data", async ({ page }) => {
  const requests = await serve(page, { plugins: [], templates: [] });
  await page.route("**/api/repos/wing/runs/r17", (route) => route.fulfill({
    json: {
      id: "r17", profile: "study", state: "completed", actor: "ada",
      report: {
        stages: [{
          stage: "solve", wall_seconds: 2, outputs: { residuals: "r", surface_field: "s" },
        }],
      },
    },
  }));
  await page.routeWebSocket(/\/ws\/repos\/wing\/runs\/r17/, (socket) => {
    socket.send(JSON.stringify({
      type: "log", level: "info", message: "Saved results", timestamp: "2026-01-01T01:02:03Z",
    }));
  });
  await page.goto("/wing/actions/r17");
  await expect(page.locator(".log-terminal")).toContainText("Saved results");
  for (const output of ["residuals", "surface_field"]) {
    await expect(page.locator(`a[download][title="${output}"]`)).toHaveAttribute(
      "href", new URL(`/api/repos/wing/runs/r17/outputs/solve/${output}`, page.url()).href,
    );
  }
  expect(requests.filter((url) => url.includes("/outputs/"))).toEqual([]);
});
