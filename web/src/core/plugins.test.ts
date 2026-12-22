import { describe, expect, it, vi } from "vitest";
import type { ApiClient } from "./api";
import { loadPlugins, NO_PLUGINS, parsePluginRegistry, pluginAssetUrl, type PluginLoader } from "./plugins";
import { orderTemplates, templateLabel } from "./templates";

const root = new URL("https://talos.test/bench/");
const lapsim = { id: "lapsim", js: "/api/plugins/lapsim/index.js", css: "/api/plugins/lapsim/style.css" };

function clientFor(payload: unknown): ApiClient {
  return { pluginBase: "api/plugins/", plugins: async () => payload } as unknown as ApiClient;
}

function loaderFor(modules: Record<string, unknown>) {
  return {
    root,
    importModule: vi.fn(async (url: string) => {
      if (!(url in modules)) throw new Error(`Failed to fetch ${url}`);
      return { default: modules[url] };
    }),
    addStylesheet: vi.fn(async () => undefined),
  } satisfies PluginLoader;
}

describe("plugin asset locations", () => {
  it("resolves the published path under the Workbench root", () => {
    expect(pluginAssetUrl("api/plugins/", "lapsim", lapsim.js, "index.js", root))
      .toBe("https://talos.test/bench/api/plugins/lapsim/index.js");
    expect(pluginAssetUrl("plugins/", "lapsim", "plugins/lapsim/style.css", "style.css", root))
      .toBe("https://talos.test/bench/plugins/lapsim/style.css");
  });

  it.each([
    "https://evil.test/api/plugins/lapsim/index.js",
    "//evil.test/api/plugins/lapsim/index.js",
    "/api/plugins/other/index.js",
    "/api/plugins/lapsim/../../repos/wing/file?path=index.js",
    "/api/repos/wing/file?rev=main&path=index.js",
    "data:text/javascript,alert(1)",
    "/api/plugins/lapsim/style.css",
    null,
  ])("refuses %s", (declared) => {
    expect(() => pluginAssetUrl("api/plugins/", "lapsim", declared, "index.js", root)).toThrow("Refused");
  });
});

describe("plugin registry", () => {
  it("drops malformed entries and unknown fields of the wrong type", () => {
    expect(parsePluginRegistry(null)).toEqual({ plugins: [], templates: [] });
    expect(parsePluginRegistry({
      plugins: [null, { id: "../x", js: "a" }, { id: "lapsim" }, { ...lapsim, css: undefined }],
      templates: ["fsae-rear-wing", 3, "../escape"],
    })).toEqual({ plugins: [{ ...lapsim, css: null }], templates: ["fsae-rear-wing"] });
  });

  it("loads modules and styles from the published paths", async () => {
    const views = { ReplayViewer: () => null };
    const loader = loaderFor({ "https://talos.test/bench/api/plugins/lapsim/index.js": views });
    const loaded = await loadPlugins(clientFor({ plugins: [lapsim], templates: ["f1-rear-wing"] }), loader);
    expect(loaded.exports.lapsim).toBe(views);
    expect([...loaded.installed]).toEqual(["lapsim"]);
    expect(loaded.templates).toEqual(["f1-rear-wing"]);
    expect(loaded.errors).toEqual({});
    expect(loader.addStylesheet).toHaveBeenCalledWith("lapsim", "https://talos.test/bench/api/plugins/lapsim/style.css");
  });

  it("isolates broken and hostile plugins from working ones", async () => {
    const loader = loaderFor({ "https://talos.test/bench/api/plugins/motorsport/index.js": { AeroMetrics: () => null } });
    const loaded = await loadPlugins(clientFor({
      plugins: [
        lapsim,
        { id: "openfoam", js: "https://evil.test/index.js", css: null },
        { id: "motorsport", js: "/api/plugins/motorsport/index.js", css: null },
      ],
    }), loader);
    expect(Object.keys(loaded.exports)).toEqual(["motorsport"]);
    expect(Object.keys(loaded.errors).sort()).toEqual(["lapsim", "openfoam"]);
    expect(loader.importModule.mock.calls.flat().join(" ")).not.toContain("evil.test");
  });

  it("treats clients without a registry as plugin free", async () => {
    expect(await loadPlugins({} as ApiClient, loaderFor({}))).toBe(NO_PLUGINS);
  });
});

describe("project templates", () => {
  it("keeps the established order and labels, then lists other packages", () => {
    expect(orderTemplates(["custom-kart", "f1-rear-wing", "fsae-rear-wing"]))
      .toEqual(["fsae-rear-wing", "f1-rear-wing", "custom-kart"]);
    expect(templateLabel("fsae-rear-wing")).toBe("FSAE Rear Wing (fsae-rear-wing)");
    expect(templateLabel("f1-rear-wing")).toBe("F1 Rear Wing (f1-rear-wing)");
  });
});
