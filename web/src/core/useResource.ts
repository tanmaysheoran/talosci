import { useEffect, useState } from "react";

export function useResource<T>(load: (() => Promise<T>) | null, retainKey?: string) {
  const [result, setResult] = useState<{
    load: typeof load; data?: T; error?: string; retainKey?: string;
  } | null>(null);
  useEffect(() => {
    if (!load) return;
    let current = true;
    load().then(
      (data) => { if (current) setResult({ load, data, retainKey }); },
      (error: unknown) => {
        if (current) setResult({ load, error: error instanceof Error ? error.message : String(error) });
      },
    );
    return () => { current = false; };
  }, [load, retainKey]);
  const active = result?.load === load ? result : null;
  const retained = load && retainKey !== undefined && result?.retainKey === retainKey ? result.data : undefined;
  return { data: active?.data ?? retained ?? null, error: active?.error, loading: load !== null && active === null };
}
