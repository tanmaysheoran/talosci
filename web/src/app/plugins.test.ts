import * as React from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { MemoryRouter } from "react-router";
import { afterEach, describe, expect, it, vi } from "vitest";
import { connectClient, HttpApiClient, StaticBundleClient, type ApiClient } from "../core/api";
import { NO_PLUGINS, type LoadedPlugins } from "../core/plugins";
import { NewProjectPage } from "../pages/NewProjectPage";
import { InspectorRail } from "../pages/review/InspectorRail";
import { ReviewSummary } from "../pages/review/ReviewSummary";
import type { EnrichedDiffPayload, StaticDemoBundle } from "../types";
import { PluginsContext } from "./PluginsContext";
import { SessionProvider } from "./SessionContext";
import { installWorkbenchHost } from "./workbenchHost";

const snapshot = {
  id: "a".repeat(64),
  snapshot: { message: "Raise flap", author: "Ada <ada@example.com>", actor_type: "human" },
};
const diff = {
  base_snapshot: snapshot, head_snapshot: snapshot, mesh_paths: [], files: [], gates: [],
  gate_summary: { passed: 0, warned: 0, failed: 0 },
} as unknown as EnrichedDiffPayload;

function render(element: React.ReactElement, plugins: Partial<LoadedPlugins> = {}, loading = false) {
  return renderToStaticMarkup(React.createElement(
    PluginsContext.Provider, { value: { ...NO_PLUGINS, ...plugins, loading } }, element,
  ));
}

function summary(value: EnrichedDiffPayload, plugins?: Partial<LoadedPlugins>, formats: ("markdown" | "fsae_design")[] = ["markdown"]) {
  return render(React.createElement(ReviewSummary, {
    diff: value, activeMeshDiff: null, paramCount: 0, reportFormats: formats, loading: false,
    onOpenReport: () => undefined, onJump: () => undefined,
  }), plugins);
}

function newProject(plugins: Partial<LoadedPlugins> = {}, loading = false) {
  const client = { projects: async () => ({ projects: [], default: null, mode: "standalone" }) } as unknown as ApiClient;
  return render(React.createElement(MemoryRouter, null,
    React.createElement(SessionProvider, { client, children: React.createElement(NewProjectPage) }),
  ), plugins, loading);
}

describe("plugin host", () => {
  it("shares one React and the documented Workbench API", () => {
    installWorkbenchHost();
    const host = globalThis.TalosWorkbench!;
    installWorkbenchHost();
    expect(globalThis.TalosWorkbench).toBe(host);
    expect(Object.isFrozen(host)).toBe(true);
    expect(host.React.createElement).toBe(React.createElement);
    expect(Object.keys(host).sort()).toEqual([
      "DeltaBar", "Dialog", "Icon", "React", "ResizeHandle", "humanizeCircuit", "humanizeIdentifier",
      "runPath", "useNavigate", "useRepo", "useResource", "useSession",
    ]);
  });
});

describe("plugin discovery clients", () => {
  afterEach(() => vi.unstubAllGlobals());

  it("reads the server registry and the static demo index", async () => {
    const requests: string[] = [];
    vi.stubGlobal("fetch", async (url: URL) => {
      requests.push(url.toString());
      return new Response('{"plugins":[],"templates":[]}');
    });
    const root = new URL("https://talos.test/bench/");
    await new HttpApiClient(root).plugins();
    const demo = new StaticBundleClient({ report_markdown: "# Report" } as StaticDemoBundle, root);
    await demo.plugins();
    expect(requests).toEqual(["https://talos.test/bench/api/plugins", "https://talos.test/bench/plugins/index.json"]);
    expect(demo.reportFormats).toEqual(["markdown"]);
  });

  it("fails cleanly without falling back to demo-data.json when health fails", async () => {
    const requests: string[] = [];
    vi.stubGlobal("fetch", async (url: URL | string) => {
      requests.push(url.toString());
      return new Response("Not found", { status: 404 });
    });
    await expect(connectClient()).rejects.toThrow("Could not connect to TalosCI.");
    expect(requests.some((url) => url.includes("demo-data.json"))).toBe(false);
  });
});

describe("pages without plugins", () => {
  it("omits domain metrics, circuits, and the design brief", () => {
    const html = summary({ ...diff, circuits: [{ circuit: "monza" }] } as unknown as EnrichedDiffPayload);
    for (const text of ["Weighted lap", "Full-car", "Circuits", "FSAE Brief"]) expect(html).not.toContain(text);
    expect(html).toContain("Max Hausdorff");
    expect(html).toContain("PR Report");
  });

  it("does not report regulation compliance without a geometry check", () => {
    const html = render(React.createElement(InspectorRail, {
      railTab: "geometry", onSelectTab: () => undefined, gates: [], geometryCheck: null, activeMeshDiff: null,
    }));
    expect(html).toContain("Not checked");
    expect(html).not.toContain("0 violations");
  });

  it("offers an empty project only", () => {
    const html = newProject();
    expect(html).toContain('<option value="" selected="">Empty project');
    expect(html).not.toContain("rear-wing");
    expect(html).not.toContain("Regulation profile");
  });
});

describe("pages with plugins", () => {
  it("mounts aero metrics next to the lap and mesh metrics", () => {
    const html = summary(diff, {
      installed: new Set(["lapsim", "motorsport"]),
      exports: { motorsport: { AeroMetrics: () => React.createElement("i", null, "aero cells") }, lapsim: { CircuitsBand: () => null } },
    }, ["markdown", "fsae_design"]);
    expect(html).toMatch(/Weighted lap.*aero cells.*Max Hausdorff/);
    expect(html).toContain("FSAE Brief");
  });

  it("defaults to empty project with installed starters selectable and waits for discovery", () => {
    const html = newProject({ installed: new Set(["motorsport"]), templates: ["f1-rear-wing", "fsae-rear-wing"] });
    expect(html).toContain('<option value="" selected="">Empty project');
    expect(html).toContain('<option value="fsae-rear-wing">FSAE Rear Wing (fsae-rear-wing)</option>');
    expect(html).toContain('<option value="f1-rear-wing">F1 Rear Wing (f1-rear-wing)</option>');
    expect(html).toContain("Regulation profile");
    expect(newProject({}, true)).toMatch(/type="submit"[^>]*disabled/);
  });
});
