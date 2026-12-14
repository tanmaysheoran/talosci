import { useCallback, useEffect, useState } from "react";

export interface TabLink {
  type: string;
  rev?: string;
  path?: string;
}

export interface WorkbenchRoute {
  repo: string;
  base: string;
  head: string;
  tabs: TabLink[];
  active: string;
}

export function tabId(tab: TabLink) {
  return tab.type === "file" ? JSON.stringify(["file", tab.rev, tab.path]) : tab.type;
}

export function parseRoute(hash: string): WorkbenchRoute {
  const params = new URLSearchParams(hash.replace(/^#\??/, ""));
  const tabs: TabLink[] = [];
  for (const raw of params.getAll("tab")) {
    try {
      const value: unknown = JSON.parse(raw);
      if (typeof value === "string" && value !== "file") tabs.push({ type: value });
      if (Array.isArray(value) && value.length === 3 && value[0] === "file"
        && typeof value[1] === "string" && value[1] && typeof value[2] === "string" && value[2]) {
        tabs.push({ type: "file", rev: value[1], path: value[2] });
      }
    } catch {
      // A malformed tab shouldn't invalidate other tabs in a shared URL.
    }
  }
  return {
    repo: params.get("repo") ?? "",
    base: params.get("base") ?? "",
    head: params.get("head") ?? "",
    tabs: [...new Map(tabs.map((tab) => [tabId(tab), tab])).values()],
    active: params.get("active") ?? "",
  };
}

export function formatRoute(route: WorkbenchRoute) {
  const params = new URLSearchParams();
  for (const key of ["repo", "base", "head", "active"] as const) {
    if (route[key]) params.set(key, route[key]);
  }
  for (const tab of route.tabs) {
    params.append("tab", tab.type === "file" ? tabId(tab) : JSON.stringify(tab.type));
  }
  return `#${params.toString()}`;
}

export function useRoute() {
  const [route, setRoute] = useState(() => parseRoute(window.location.hash));
  useEffect(() => {
    const update = () => setRoute(parseRoute(window.location.hash));
    window.addEventListener("hashchange", update);
    return () => window.removeEventListener("hashchange", update);
  }, []);

  const navigate = useCallback((next: WorkbenchRoute, replace = false) => {
    const hash = formatRoute(next);
    if (window.location.hash !== hash) {
      if (replace) window.history.replaceState(null, "", hash);
      else window.history.pushState(null, "", hash);
    }
    setRoute(next);
  }, []);
  return { route, navigate };
}
