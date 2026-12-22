import type { ApiClient } from "./api";

export interface PluginEntry {
  id: string;
  js: string;
  css: string | null;
}

export interface PluginRegistry {
  plugins: PluginEntry[];
  templates: string[];
}

export type PluginExports = Record<string, unknown>;

export interface LoadedPlugins {
  installed: ReadonlySet<string>;
  exports: Readonly<Record<string, PluginExports>>;
  errors: Readonly<Record<string, string>>;
  templates: readonly string[];
}

export interface PluginLoader {
  root: URL;
  importModule: (url: string) => Promise<{ default?: unknown }>;
  addStylesheet: (id: string, url: string) => Promise<void>;
}

export const NO_PLUGINS: LoadedPlugins = {
  installed: new Set(),
  exports: {},
  errors: {},
  templates: [],
};

const PLUGIN_ID = /^[a-z0-9][a-z0-9_-]{0,63}$/;
const TEMPLATE_ID = /^[A-Za-z0-9][A-Za-z0-9_.-]{0,63}$/;

export function pluginAssetUrl(
  base: string,
  id: string,
  declared: unknown,
  file: "index.js" | "style.css",
  root: URL,
): string {
  const path = `${base}${id}/${file}`;
  if (!PLUGIN_ID.test(id) || (declared !== path && declared !== `/${path}`)) {
    throw new Error(`Refused the ${file} location declared by plugin "${id}".`);
  }
  return new URL(path, root).toString();
}

export function parsePluginRegistry(payload: unknown): PluginRegistry {
  const { plugins, templates } = (payload ?? {}) as Partial<Record<keyof PluginRegistry, unknown>>;
  const entries = (Array.isArray(plugins) ? plugins : []).filter(
    (entry): entry is PluginEntry =>
      typeof entry?.id === "string" && PLUGIN_ID.test(entry.id) && typeof entry.js === "string",
  );
  return {
    plugins: [...new Map(entries.map((entry) => [entry.id, { ...entry, css: entry.css ?? null }])).values()],
    templates: (Array.isArray(templates) ? templates : []).filter(
      (slug): slug is string => typeof slug === "string" && TEMPLATE_ID.test(slug),
    ),
  };
}

export async function loadPlugins(client: ApiClient, loader: PluginLoader): Promise<LoadedPlugins> {
  if (!client.plugins || !client.pluginBase) return NO_PLUGINS;
  const base = client.pluginBase;
  const registry = parsePluginRegistry(await client.plugins());
  const exports: Record<string, PluginExports> = {};
  const errors: Record<string, string> = {};

  await Promise.all(registry.plugins.map(async ({ id, js, css }) => {
    try {
      const script = pluginAssetUrl(base, id, js, "index.js", loader.root);
      const style = css === null ? null : pluginAssetUrl(base, id, css, "style.css", loader.root);
      const [module] = await Promise.all([
        loader.importModule(script),
        style === null ? undefined : loader.addStylesheet(id, style),
      ]);
      if (typeof module.default !== "object" || module.default === null) {
        throw new Error(`Plugin "${id}" has no default export.`);
      }
      exports[id] = module.default as PluginExports;
    } catch (error) {
      errors[id] = error instanceof Error ? error.message : String(error);
    }
  }));

  return {
    installed: new Set(registry.plugins.map(({ id }) => id)),
    exports,
    errors,
    templates: registry.templates,
  };
}

export function addPluginStylesheet(id: string, url: string): Promise<void> {
  if (document.head.querySelector(`link[data-talos-plugin="${id}"]`)) return Promise.resolve();
  return new Promise((resolve) => {
    const link = document.createElement("link");
    link.rel = "stylesheet";
    link.href = url;
    link.dataset.talosPlugin = id;
    link.onload = () => resolve();
    link.onerror = () => {
      link.remove();
      resolve();
    };
    document.head.insertBefore(link, document.head.querySelector('link[rel="stylesheet"], style'));
  });
}
