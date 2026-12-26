import { useCallback } from "react";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { useResource } from "../../core/useResource";
import type { PendingMergeState } from "../../viewers/review/meshMergeTypes";
import { isPendingMerge } from "./PendingMergePanel";

export interface BranchMerge {
  branch: string;
  merge: PendingMergeState;
}

export function usePendingMerges(enabled: boolean): { merges: BranchMerge[]; error?: string } {
  const { repo, version } = useRepo();
  const { client } = useSession();
  const load = useCallback(async () => {
    const { branches } = await client.repoData!<{ branches: string[] }>(repo, "merges");
    const merges = await Promise.all(branches.map(async (branch) => ({
      branch,
      merge: await client.repoData!<PendingMergeState>(repo, `merge?branch=${encodeURIComponent(branch)}`),
    })));
    return merges.filter(({ merge }) => isPendingMerge(merge));
  }, [client, repo, version]);
  const { data, error } = useResource(enabled && client.repoData ? load : null, `merges:${repo}`);
  return { merges: data ?? [], error };
}
