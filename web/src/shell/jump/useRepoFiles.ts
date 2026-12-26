import { useEffect, useMemo, useRef, useState } from "react";
import { useSession } from "../../app/SessionContext";
import type { Prepared } from "./rank";
import { prepareFiles, type JumpRepo } from "./results";

export function useRepoFiles(repo: JumpRepo | null, wanted: boolean): {
  files: Prepared<string>[] | null;
  loading: boolean;
  failed: boolean;
} {
  const { client } = useSession();
  const cache = useRef(new Map<string, Prepared<string>[]>());
  const [, setArrived] = useState(0);
  const [failedKey, setFailedKey] = useState("");
  const rev = repo ? repo.snapshot ?? repo.ref : "";
  const key = useMemo(
    () => repo?.ready ? JSON.stringify([repo.repo, rev, repo.snapshot ? 0 : repo.version]) : "",
    [repo, rev],
  );
  const name = repo?.repo ?? "";

  useEffect(() => {
    if (!wanted || !key || cache.current.has(key)) return;
    let current = true;
    setFailedKey("");
    client.tree(name, rev).then((tree) => {
      cache.current.set(key, prepareFiles(tree.entries.map(({ path }) => path)));
      if (current) setArrived((count) => count + 1);
    }).catch(() => {
      if (current) setFailedKey(key);
    });
    return () => {
      current = false;
    };
  }, [client, name, rev, key, wanted]);

  const files = cache.current.get(key) ?? null;
  const failed = key !== "" && failedKey === key;
  return { files, failed, loading: wanted && repo !== null && files === null && !failed };
}
