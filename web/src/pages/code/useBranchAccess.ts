import { useMemo } from "react";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import type { FileAccess } from "../../core/actions/fileActions";
import { isProtectedBranch } from "../../core/actions/branchActions";

export interface BranchAccess {
  branch: string | undefined;
  access: FileAccess;
}

export function useBranchAccess(ref: string, rev: string | null | undefined): BranchAccess {
  const { client, mode } = useSession();
  const { status, branches, canWrite, isRepoAdmin } = useRepo();
  const mutable = canWrite && Boolean(client.mutate);
  const branch = (ref === "HEAD" ? status?.status.branch : ref) ?? undefined;
  const unborn = branch === status?.status.branch && status?.status.head_snapshot === null;
  const tip = branches.find(({ name }) => name === branch)?.target;
  const atTip = rev === null ? unborn : tip === rev;
  const ready = mutable && status !== null && rev !== undefined;
  const reserved = mode === "server" && !isRepoAdmin && branch !== undefined && isProtectedBranch(branch);

  return useMemo((): BranchAccess => {
    if (!ready) return { branch, access: { state: "none" } };
    if (!atTip) return { branch, access: { state: "blocked", reason: "Switch to a branch tip to change files." } };
    if (reserved) return { branch, access: { state: "blocked", reason: `Only project admins can change ${branch}.` } };
    return { branch, access: { state: "write" } };
  }, [ready, atTip, reserved, branch]);
}
