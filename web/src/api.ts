import type {
  AuditPayload,
  DagPayload,
  EnrichedDiffPayload,
  PreviewMeshData,
  RepoStatusPayload,
  SnapshotsPayload,
  StaticDemoBundle,
} from "./types";

let staticBundleCache: StaticDemoBundle | null = null;
let isStaticMode = false;

export function getIsStaticMode(): boolean {
  return isStaticMode;
}

async function tryLoadStaticDemo(): Promise<StaticDemoBundle | null> {
  if (staticBundleCache) return staticBundleCache;
  try {
    const res = await fetch("./demo-data.json");
    if (!res.ok) return null;
    const data = (await res.json()) as StaticDemoBundle;
    if (data && data.mode === "static_demo") {
      staticBundleCache = data;
      isStaticMode = true;
      return data;
    }
  } catch {
    // ignore
  }
  return null;
}

async function fetchJson<T>(url: string): Promise<T> {
  const res = await fetch(url);
  if (!res.ok) {
    const txt = await res.text();
    throw new Error(`HTTP ${res.status}: ${txt}`);
  }
  return (await res.json()) as T;
}

export async function initApiMode(): Promise<{
  staticDemo: boolean;
  defaultBase?: string;
  defaultHead?: string;
}> {
  try {
    const res = await fetch("./api/health", { signal: AbortSignal.timeout(1500) });
    if (res.ok) {
      isStaticMode = false;
      return { staticDemo: false };
    }
  } catch {
    // Live API unavailable — fall back seamlessly to static interactive 3D demo bundle
  }
  const bundle = await tryLoadStaticDemo();
  if (bundle) {
    return {
      staticDemo: true,
      defaultBase: bundle.default_base,
      defaultHead: bundle.default_head,
    };
  }
  return { staticDemo: false };
}

export async function fetchStatus(): Promise<RepoStatusPayload> {
  if (isStaticMode) {
    const b = await tryLoadStaticDemo();
    if (b) return b.status;
  }
  return fetchJson<RepoStatusPayload>("./api/status");
}

export async function fetchSnapshots(limit = 50): Promise<SnapshotsPayload> {
  if (isStaticMode) {
    const b = await tryLoadStaticDemo();
    if (b) return b.snapshots;
  }
  return fetchJson<SnapshotsPayload>(`./api/snapshots?limit=${limit}`);
}

export async function fetchDiff(
  base: string,
  head: string
): Promise<EnrichedDiffPayload> {
  if (isStaticMode) {
    const b = await tryLoadStaticDemo();
    if (b) return b.diff;
  }
  const qs = new URLSearchParams({
    base,
    head,
    heatmap: "true",
    traces: "true",
  });
  return fetchJson<EnrichedDiffPayload>(`./api/diff?${qs.toString()}`);
}

export async function fetchMeshPreview(
  rev: string,
  path: string,
  sideHint?: "base" | "head",
  maxTriangles = 40000
): Promise<PreviewMeshData | null> {
  if (isStaticMode) {
    const b = await tryLoadStaticDemo();
    if (b) {
      const m = b.meshes[path];
      if (!m) return null;
      if (sideHint === "base" || rev === b.default_base) return m.base ?? null;
      return m.head ?? m.base ?? null;
    }
  }
  const qs = new URLSearchParams({
    rev,
    path,
    max_triangles: String(maxTriangles),
  });
  try {
    return await fetchJson<PreviewMeshData>(`./api/mesh/preview?${qs.toString()}`);
  } catch {
    return null;
  }
}

export async function fetchDag(rev = "HEAD"): Promise<DagPayload> {
  if (isStaticMode) {
    const b = await tryLoadStaticDemo();
    if (b) return b.dag;
  }
  const qs = new URLSearchParams({ rev });
  return fetchJson<DagPayload>(`./api/dag?${qs.toString()}`);
}

export async function fetchAudit(actorType?: string): Promise<AuditPayload> {
  if (isStaticMode) {
    const b = await tryLoadStaticDemo();
    if (b) {
      if (!actorType) return b.audit;
      return {
        ...b.audit,
        entries: b.audit.entries.filter((e) => e.actor_type === actorType),
      };
    }
  }
  const qs = new URLSearchParams({ limit: "120" });
  if (actorType) qs.set("actor_type", actorType);
  return fetchJson<AuditPayload>(`./api/audit?${qs.toString()}`);
}

export async function fetchReportMarkdown(
  base: string,
  head: string,
  format: "markdown" | "fsae_design" = "markdown"
): Promise<string> {
  if (isStaticMode) {
    const b = await tryLoadStaticDemo();
    if (b) {
      return format === "fsae_design" && b.report_fsae_design
        ? b.report_fsae_design
        : b.report_markdown;
    }
  }
  const qs = new URLSearchParams({ base, head, format });
  const res = await fetch(`./api/report?${qs.toString()}`);
  if (!res.ok) throw new Error(`Failed to fetch report (${res.status})`);
  return res.text();
}

export async function triggerPipelineRun(
  profile = "fast"
): Promise<Record<string, unknown>> {
  const res = await fetch("./api/run", {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify({ profile }),
  });
  if (!res.ok) {
    const txt = await res.text();
    throw new Error(`Pipeline run failed: ${txt}`);
  }
  return (await res.json()) as Record<string, unknown>;
}
