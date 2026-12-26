import { useCallback, useMemo, useRef } from "react";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import type { Tree } from "../../core/api";
import { useResource } from "../../core/useResource";

export function useSnapshotTree(ref: string, { sizes = false } = {}) {
  const { client, staticDemo } = useSession();
  const { repo, version } = useRepo();
  const load = useCallback(() => client.tree(repo, ref), [client, repo, ref, version]);
  const names = useResource(load, `tree:${repo}:${ref}`);
  const rev = names.data?.rev ?? null;
  const loadSizes = useCallback(() => client.tree(repo, rev!, { sizes: true }), [client, repo, rev]);
  const sized = useResource(sizes && rev !== null && !staticDemo ? loadSizes : null);

  const seen = useRef(new Map<string, number | null>());
  const settled = Boolean(sized.data ?? sized.error);

  const tree = useMemo((): Tree | null => {
    if (!names.data) return null;
    for (const { artifact_id, size_bytes } of sized.data?.entries ?? []) {
      seen.current.set(artifact_id, size_bytes ?? null);
    }
    return {
      rev: names.data.rev,
      entries: names.data.entries.map((entry) => ({
        ...entry,
        size_bytes: seen.current.get(entry.artifact_id) ?? (settled ? null : undefined),
      })),
    };
  }, [names.data, sized.data, settled]);

  return { tree, error: names.error, loading: names.loading, reload: names.reload };
}
