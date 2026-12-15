import { useCallback, useEffect, useState } from "react";

export interface UseResourceOptions {
  retainKey?: string;
  pollMs?: number;
}

export function useResource<T>(
  load: (() => Promise<T>) | null,
  retainKeyOrOptions?: string | UseResourceOptions,
) {
  const retainKey = typeof retainKeyOrOptions === "string"
    ? retainKeyOrOptions
    : retainKeyOrOptions?.retainKey;
  const pollMs = typeof retainKeyOrOptions === "string"
    ? undefined
    : retainKeyOrOptions?.pollMs;

  const [reloadTick, setReloadTick] = useState(0);
  const [result, setResult] = useState<{
    load: typeof load;
    tick: number;
    data?: T;
    error?: string;
    retainKey?: string;
  } | null>(null);

  const reload = useCallback(() => {
    setReloadTick((tick) => tick + 1);
  }, []);

  useEffect(() => {
    if (!load) return;
    let current = true;
    load().then(
      (data) => {
        if (current) setResult({ load, tick: reloadTick, data, retainKey });
      },
      (error: unknown) => {
        if (current) {
          setResult((prev) => ({
            load,
            tick: reloadTick,
            data: retainKey !== undefined && prev?.retainKey === retainKey ? prev.data : undefined,
            error: error instanceof Error ? error.message : String(error),
            retainKey,
          }));
        }
      },
    );
    return () => {
      current = false;
    };
  }, [load, retainKey, reloadTick]);

  useEffect(() => {
    if (!load || !pollMs || pollMs <= 0) return;
    let timer: number | undefined;

    const schedule = () => {
      if (timer !== undefined) window.clearInterval(timer);
      if (typeof document !== "undefined" && document.hidden) return;
      timer = window.setInterval(() => {
        if (typeof document === "undefined" || !document.hidden) {
          setReloadTick((tick) => tick + 1);
        }
      }, pollMs);
    };

    const onVisibility = () => {
      if (typeof document !== "undefined" && document.hidden) {
        if (timer !== undefined) {
          window.clearInterval(timer);
          timer = undefined;
        }
      } else {
        setReloadTick((tick) => tick + 1);
        schedule();
      }
    };

    schedule();
    if (typeof document !== "undefined") {
      document.addEventListener("visibilitychange", onVisibility);
    }
    return () => {
      if (timer !== undefined) window.clearInterval(timer);
      if (typeof document !== "undefined") {
        document.removeEventListener("visibilitychange", onVisibility);
      }
    };
  }, [load, pollMs]);

  const active = result?.load === load && result?.tick === reloadTick ? result : null;
  const sameLoadPrevious = result?.load === load ? result.data : undefined;
  const retained = load && retainKey !== undefined && result?.retainKey === retainKey ? result.data : undefined;
  const data = active?.data ?? sameLoadPrevious ?? retained ?? null;
  const inFlight = load !== null && active === null;
  const loading = inFlight && data === null;
  const refreshing = inFlight && data !== null;

  return {
    data,
    error: active?.error,
    loading,
    refreshing,
    reload,
  };
}
