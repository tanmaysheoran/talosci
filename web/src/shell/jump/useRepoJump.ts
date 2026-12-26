import { useEffect, useMemo } from "react";
import { useLocation, useNavigate } from "react-router";
import { actionsPath, branchesPath, pullsPath, repoPath, splitRefPath } from "../../app/paths";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { useShortcut } from "../../core/shortcuts";
import { usePublishJumpRepo } from "./JumpContext";
import { fileRecents, projectRecents, pushRecent } from "./recents";
import type { JumpRepo } from "./results";

const SNAPSHOT = /^[0-9a-f]{64}$/i;

function decoded(segment: string): string {
  try {
    return decodeURIComponent(segment);
  } catch {
    return segment;
  }
}

export function useRepoJump(pages: JumpRepo["pages"], compareHref: string): void {
  const { staticDemo } = useSession();
  const { repo, project, status, snapshots, branches, branchNames, defaultBranch, version } = useRepo();
  const { pathname } = useLocation();
  const navigate = useNavigate();

  const [, section, ...splat] = pathname.split("/").filter(Boolean);
  const browsing = section === "blob" || section === "tree";
  const at = browsing ? splitRefPath(splat.map(decoded), branchNames) : null;
  const ref = at?.ref || defaultBranch;
  const openFile = section === "blob" && status ? at?.path ?? "" : "";
  const snapshot = branches.find(({ name }) => name === ref)?.target
    ?? (SNAPSHOT.test(ref) ? ref : ref === "HEAD" ? status?.status.head_snapshot ?? null : null);

  const ready = status !== null;
  const pagesKey = JSON.stringify(pages);
  const published = useMemo<JumpRepo>(
    () => ({
      repo, ref, snapshot, ready, version, branches,
      commits: snapshots?.snapshots ?? [],
      pages: JSON.parse(pagesKey) as JumpRepo["pages"],
    }),
    [repo, ref, snapshot, ready, version, branches, snapshots, pagesKey],
  );
  usePublishJumpRepo(published);

  const known = Boolean(project);
  useEffect(() => {
    if (!staticDemo && known) pushRecent(projectRecents(), repo);
  }, [staticDemo, known, repo]);
  useEffect(() => {
    if (!staticDemo && openFile) pushRecent(fileRecents(repo), openFile);
  }, [staticDemo, repo, openFile]);

  const go = (to: string) => () => void navigate(to);
  useShortcut("g c", "Go to Code", go(repoPath(repo)), !staticDemo);
  useShortcut("g p", "Go to Pulls", go(pullsPath(repo)), !staticDemo);
  useShortcut("g a", "Go to Actions", go(actionsPath(repo)), !staticDemo);
  useShortcut("g b", "Go to Branches", go(branchesPath(repo)));
  useShortcut("g d", "Go to Compare", go(compareHref));
}
