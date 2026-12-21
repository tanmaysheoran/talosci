import { useCallback, useState } from "react";

export function useAsyncAction() {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");

  const run = useCallback(async <T,>(
    task: () => Promise<T>,
    options?: { notice?: string; keepNotice?: boolean },
  ): Promise<T | undefined> => {
    setBusy(true);
    setError("");
    if (!options?.keepNotice) setNotice("");
    try {
      const result = await task();
      if (options?.notice) setNotice(options.notice);
      return result;
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
      return undefined;
    } finally {
      setBusy(false);
    }
  }, []);

  return { busy, error, notice, setError, setNotice, run };
}
