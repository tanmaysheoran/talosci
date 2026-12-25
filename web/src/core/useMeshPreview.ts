import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { PreviewMeshData } from "../types";
import {
  deviceTriangleBudget, originalUnavailable, refinePreview,
  type LoadedPreview, type PreviewDetail, type PreviewSource,
} from "./previewTiers";

export interface PreviewControl {
  detail: PreviewDetail;
  setDetail: (detail: PreviewDetail) => void;
  refining: boolean;
  /** A failed refinement. The last loaded geometry stays on screen. */
  error: string | null;
  retry: () => void;
  limited: boolean;
}

export interface MeshPreviewResult {
  meshes: (PreviewMeshData | null)[];
  /** The model whose geometry is displayed. */
  viewKey: string | undefined;
  loading: boolean;
  /** Set when no usable geometry could be loaded. Failed refinements are reported by `control`. */
  error: string | null;
  reload: () => void;
  /** Absent for static bundles and files parsed in the browser, which have a single level of detail. */
  control: PreviewControl | undefined;
}

interface Job {
  source: PreviewSource;
  detail: PreviewDetail;
  attempt: number;
}

interface Shown {
  source: PreviewSource;
  loads: (LoadedPreview | null)[];
}

const NOTHING: (PreviewMeshData | null)[] = [];

/** Load a preview progressively. `source` must be memoized, because a new source restarts loading. */
export function useMeshPreview(source: PreviewSource | null): MeshPreviewResult {
  const [detail, setDetail] = useState<PreviewDetail>("auto");
  const [attempt, setAttempt] = useState(0);
  const [shown, setShown] = useState<Shown | null>(null);
  const [finished, setFinished] = useState<{ job: Job; error: string | null } | null>(null);
  const shownRef = useRef<Shown | null>(null);
  const budget = useMemo(() => deviceTriangleBudget(), []);

  useEffect(() => {
    if (!source) {
      shownRef.current = null;
      setShown(null);
      return;
    }
    const controller = new AbortController();
    const { signal } = controller;
    const job = { source, detail, attempt };
    const prior = shownRef.current?.source === source ? shownRef.current.loads : undefined;
    const finish = (error: string | null) => {
      if (signal.aborted) return;
      setFinished({ job, error });
      controller.abort();
    };
    refinePreview({
      source, detail, budget, signal, prior,
      onProgress: (loads) => {
        shownRef.current = { source, loads };
        setShown(shownRef.current);
      },
    }).then(
      () => finish(null),
      (error: unknown) => finish(error instanceof Error ? error.message : String(error)),
    );
    return () => controller.abort();
  }, [source, detail, attempt, budget]);

  const retry = useCallback(() => setAttempt((value) => value + 1), []);
  const loads = source && shown?.source.key === source.key ? shown.loads : null;
  const meshes = useMemo(() => loads?.map((load) => load?.mesh ?? null) ?? NOTHING, [loads]);
  const done = finished !== null && finished.job.source === source
    && finished.job.detail === detail && finished.job.attempt === attempt;
  const failure = done ? finished.error : null;
  const control = loads?.some((load) => load && load.limit > 0)
    ? { detail, setDetail, refining: !done, error: failure, retry, limited: originalUnavailable(loads, budget) }
    : undefined;

  return {
    meshes,
    viewKey: source?.key,
    loading: source !== null && loads === null && !done,
    error: control ? null : failure,
    reload: retry,
    control,
  };
}
