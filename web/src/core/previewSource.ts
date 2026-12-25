import type { PreviewMeshData } from "../types";
import type { ApiClient } from "./api";
import type { PreviewLoad, PreviewRequest, PreviewSource } from "./previewTiers";

type PreviewClient = Pick<ApiClient, "meshPreview" | "meshPreviewDetail">;

export interface PreviewTarget {
  rev: string;
  path: string;
  side?: "base" | "head";
  extra?: Record<string, string>;
  /** Used when the server has no preview for this file. */
  fallback?: () => Promise<PreviewMeshData>;
}

async function loadTarget(
  client: PreviewClient, repo: string, target: PreviewTarget, request: PreviewRequest, signal: AbortSignal, snapshot?: string,
): Promise<PreviewLoad | null> {
  const { rev, path, side, extra, fallback } = target;
  if (client.meshPreviewDetail) {
    const load = await client.meshPreviewDetail(repo, snapshot ?? rev, path, { ...request, extra, signal });
    if (load) return load;
    if (snapshot) return null;
  } else {
    const mesh = await client.meshPreview(repo, rev, path, side, extra);
    if (mesh) return { mesh, limit: 0 };
  }
  signal.throwIfAborted();
  return fallback ? { mesh: await fallback(), limit: 0 } : null;
}

/** Build one source for a single model or a base and head pair, keeping both sides at the same detail. */
export function previewSource(client: PreviewClient, repo: string, key: string, targets: PreviewTarget[]): PreviewSource {
  return {
    key,
    count: targets.length,
    load: (index, request, signal, snapshot) => loadTarget(client, repo, targets[index], request, signal, snapshot),
  };
}
