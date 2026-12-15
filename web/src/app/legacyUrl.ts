import {
  accountSettingsPath,
  auditPath,
  blobPath,
  branchesPath,
  comparePath,
  repoPath,
} from "./paths";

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

export function tabId(tab: TabLink): string {
  return tab.type === "file" ? JSON.stringify(["file", tab.rev, tab.path]) : tab.type;
}

export function parseRoute(hash: string): WorkbenchRoute {
  const params = new URLSearchParams(hash.replace(/^#\??/, ""));
  const tabs: TabLink[] = [];
  for (const raw of params.getAll("tab")) {
    try {
      const value: unknown = JSON.parse(raw);
      if (typeof value === "string" && value !== "file") tabs.push({ type: value });
      if (
        Array.isArray(value)
        && value.length === 3
        && value[0] === "file"
        && typeof value[1] === "string"
        && value[1]
        && typeof value[2] === "string"
        && value[2]
      ) {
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

export function isLegacyHash(hash: string): boolean {
  if (!hash || hash === "#" || hash.startsWith("#/")) return false;
  const raw = hash.replace(/^#\??/, "");
  const params = new URLSearchParams(raw);
  return params.has("repo") || params.has("tab") || params.has("active") || params.has("base") || params.has("head");
}

function parseActiveTab(active: string, tabs: TabLink[]): TabLink | undefined {
  if (active) {
    try {
      const parsed: unknown = JSON.parse(active);
      if (
        Array.isArray(parsed)
        && parsed.length === 3
        && parsed[0] === "file"
        && typeof parsed[1] === "string"
        && typeof parsed[2] === "string"
      ) {
        return { type: "file", rev: parsed[1], path: parsed[2] };
      }
      if (typeof parsed === "string" && parsed) {
        return { type: parsed };
      }
    } catch {
      return { type: active };
    }
  }
  return tabs[0];
}

export function mapLegacyHash(hash: string): string | null {
  if (!isLegacyHash(hash)) return null;
  const route = parseRoute(hash);
  const target = parseActiveTab(route.active, route.tabs);
  if (target?.type === "account") return accountSettingsPath();
  if (!route.repo) return "/";

  if (target?.type === "file" && target.rev && target.path) {
    return blobPath(route.repo, target.rev, target.path);
  }
  if (target?.type === "replay") {
    return route.base && route.head
      ? comparePath(route.repo, route.base, route.head, "replay")
      : repoPath(route.repo);
  }
  if (target?.type === "review") {
    return route.base && route.head
      ? comparePath(route.repo, route.base, route.head, "review")
      : repoPath(route.repo);
  }
  if (target?.type === "branches") return branchesPath(route.repo);
  if (target?.type === "audit") return auditPath(route.repo);

  if (route.base && route.head) {
    return comparePath(route.repo, route.base, route.head);
  }
  return repoPath(route.repo);
}

export function clearLegacyStorage(): void {
  const storages: Storage[] = [];
  try {
    if (typeof window !== "undefined" && window.localStorage) storages.push(window.localStorage);
  } catch {
    // Ignore storage access errors in restricted environments.
  }
  try {
    if (typeof window !== "undefined" && window.sessionStorage) storages.push(window.sessionStorage);
  } catch {
    // Ignore storage access errors in restricted environments.
  }
  for (const storage of storages) {
    const toRemove: string[] = [];
    for (let i = 0; i < storage.length; i++) {
      const key = storage.key(i);
      if (key && (key.startsWith("talos-route:") || key.startsWith("talos-dock:"))) {
        toRemove.push(key);
      }
    }
    for (const key of toRemove) {
      storage.removeItem(key);
    }
  }
}

export function migrateLegacyUrl(mode: "browser" | "hash"): string | null {
  if (typeof window === "undefined") return null;
  const mapped = mapLegacyHash(window.location.hash);
  if (!mapped) return null;
  if (mode === "hash") {
    window.history.replaceState(null, "", `#${mapped}`);
  } else {
    const base = new URL(document.baseURI || window.location.origin);
    const prefix = base.pathname.replace(/\/$/, "");
    window.history.replaceState(null, "", `${prefix}${mapped}`);
  }
  return mapped;
}
