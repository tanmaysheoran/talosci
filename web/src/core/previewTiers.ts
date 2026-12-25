import type { PreviewMeshData } from "../types";
import { MAX_PREVIEW_TRIANGLES } from "./binaryPreview";

export type PreviewDetail = "auto" | "standard" | "high" | "original";

export const FIRST_TIER = 50_000;
export const STANDARD_TIER = 250_000;
export const HIGH_TIER = 1_000_000;
/** Largest budget accepted by servers that only return JSON previews. */
export const LEGACY_LIMIT = 200_000;

/** The server cannot represent this mesh within the requested budget. */
export class PreviewLimitError extends Error {}

export interface PreviewRequest {
  maxTriangles: number;
  original: boolean;
}

/** `limit` is the largest budget this source can serve. Zero means the mesh cannot be requested at another size. */
export interface PreviewLoad {
  mesh: PreviewMeshData;
  limit: number;
  snapshot?: string;
}

export interface LoadedPreview extends PreviewLoad {
  maxTriangles: number;
}

export interface PreviewSource {
  /** Identifies the displayed model. Retained geometry and the camera survive only while it is unchanged. */
  key: string;
  count: number;
  load: (index: number, request: PreviewRequest, signal: AbortSignal, snapshot?: string) => Promise<PreviewLoad | null>;
}

export interface RefineOptions {
  source: PreviewSource;
  detail: PreviewDetail;
  budget: number;
  signal: AbortSignal;
  prior?: (LoadedPreview | null)[];
  onProgress: (loads: (LoadedPreview | null)[]) => void;
}

type Target = number | "original";

const TARGETS: Record<PreviewDetail, Target[]> = {
  auto: [STANDARD_TIER, HIGH_TIER, "original"],
  standard: [STANDARD_TIER],
  high: [HIGH_TIER],
  original: ["original"],
};

/** Triangles this device can reasonably hold across every mesh in one view. */
export function deviceTriangleBudget(
  device: { deviceMemory?: number; maxTouchPoints?: number } = globalThis.navigator ?? {},
): number {
  const { deviceMemory, maxTouchPoints = 0 } = device;
  if (deviceMemory === undefined) return maxTouchPoints > 1 ? HIGH_TIER : MAX_PREVIEW_TRIANGLES;
  if (deviceMemory <= 2) return STANDARD_TIER;
  return deviceMemory <= 4 ? HIGH_TIER : MAX_PREVIEW_TRIANGLES;
}

export function meshBudget(budget: number, count: number): number {
  return Math.floor(Math.min(budget, MAX_PREVIEW_TRIANGLES) / Math.max(count, 1));
}

function nextRequest(load: LoadedPreview | null, target: Target, detail: PreviewDetail, budget: number): PreviewRequest | null {
  if (!load || load.limit === 0) return null;
  const { mesh, maxTriangles: current } = load;
  const ceiling = Math.min(budget, load.limit);
  const exhausted = mesh.original_triangle_count <= current;
  if (target === "original") {
    if (!mesh.decimated || (detail === "auto" && exhausted)) return null;
    if (mesh.original_triangle_count <= ceiling) return { maxTriangles: ceiling, original: true };
    return detail === "original" && ceiling > current ? { maxTriangles: ceiling, original: false } : null;
  }
  const maxTriangles = Math.min(target, ceiling);
  if (detail === "auto" && (!mesh.decimated || maxTriangles < current)) return null;
  if (exhausted && maxTriangles >= current) return null;
  if (mesh.decimated ? maxTriangles === current : mesh.preview_triangle_count <= maxTriangles) return null;
  return { maxTriangles, original: false };
}

/** Whether a sampled mesh can never be shown in full within the budget or the server's limit. */
export function originalUnavailable(loads: (LoadedPreview | null)[], budget: number): boolean {
  const perMesh = meshBudget(budget, loads.length);
  return loads.some((load) => load?.mesh.decimated && load.mesh.original_triangle_count > Math.min(perMesh, load.limit));
}

async function loadFirst(source: PreviewSource, index: number, budget: number, signal: AbortSignal): Promise<LoadedPreview | null> {
  const tiers = [FIRST_TIER, STANDARD_TIER, HIGH_TIER].filter((tier) => tier < budget);
  for (const maxTriangles of tiers) {
    try {
      const load = await source.load(index, { maxTriangles, original: false }, signal);
      return load && { ...load, maxTriangles };
    } catch (error) {
      if (!(error instanceof PreviewLimitError)) throw error;
      signal.throwIfAborted();
    }
  }
  const load = await source.load(index, { maxTriangles: budget, original: false }, signal);
  return load && { ...load, maxTriangles: budget };
}

/** Load a small mesh first, then replace it with more detailed ones until the requested detail is reached. */
export async function refinePreview({ source, detail, budget, signal, prior, onProgress }: RefineOptions): Promise<void> {
  const perMesh = meshBudget(budget, source.count);
  let loads = prior;
  if (!loads) {
    loads = await Promise.all(Array.from({ length: source.count }, (_, index) => loadFirst(source, index, perMesh, signal)));
    signal.throwIfAborted();
    onProgress(loads);
  }
  for (const target of TARGETS[detail]) {
    const requests: (PreviewRequest | null)[] = loads.map((load) => nextRequest(load, target, detail, perMesh));
    if (requests.every((request) => request === null)) continue;
    const previous: (LoadedPreview | null)[] = loads;
    const next = await Promise.all(requests.map(async (request, index) => {
      if (!request) return previous[index];
      try {
        const snapshot = previous[index]?.snapshot;
        const load = await source.load(index, request, signal, snapshot);
        if (!load) throw new Error("This level of detail is unavailable.");
        if (snapshot && load.snapshot && snapshot !== load.snapshot) {
          throw new Error("The preview changed snapshots during refinement.");
        }
        return { ...load, snapshot: snapshot ?? load.snapshot, maxTriangles: request.maxTriangles };
      } catch (error) {
        if (detail === "auto" && error instanceof PreviewLimitError) return previous[index];
        throw error;
      }
    }));
    signal.throwIfAborted();
    loads = next;
    onProgress(loads);
  }
}

/** Describe what is displayed, using exact counts so a sampled surface is never mistaken for the source. */
export function describePreview(mesh: PreviewMeshData): string {
  const shown = mesh.preview_triangle_count.toLocaleString();
  return mesh.decimated
    ? `Preview · ${shown} of ${mesh.original_triangle_count.toLocaleString()} triangles`
    : `Original · ${shown} triangles`;
}
