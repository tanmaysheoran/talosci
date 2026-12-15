import React, { createContext, useCallback, useContext, useMemo, useState } from "react";
import type { Project } from "../core/api";
import { useResource } from "../core/useResource";
import type { BranchInfo, RepoStatusPayload, SnapshotsPayload } from "../types";
import { useSession } from "./SessionContext";

export interface RepoContextValue {
  repo: string;
  project?: Project;
  status: RepoStatusPayload | null;
  snapshots: SnapshotsPayload | null;
  branches: BranchInfo[];
  branchNames: string[];
  defaultBranch: string;
  defaultBase: string;
  defaultHead: string;
  role?: Project["role"];
  canWrite: boolean;
  isRepoAdmin: boolean;
  version: number;
  loading: boolean;
  error?: string;
  refresh: () => void;
}

const RepoContext = createContext<RepoContextValue | null>(null);

export const RepoProvider: React.FC<{ repo: string; children: React.ReactNode }> = ({
  repo,
  children,
}) => {
  const { client, mode, projects, session, staticDemo, refreshProjects } = useSession();
  const [version, setVersion] = useState(0);

  const loadStatus = useCallback(() => client.status(repo), [client, repo, version]);
  const loadSnapshots = useCallback(() => client.snapshots(repo), [client, repo, version]);

  const statusRes = useResource(repo ? loadStatus : null, `status:${repo}`);
  const snapshotsRes = useResource(repo ? loadSnapshots : null, `snapshots:${repo}`);

  const refresh = useCallback(() => {
    setVersion((v) => v + 1);
    refreshProjects();
  }, [refreshProjects]);

  const value = useMemo<RepoContextValue>(() => {
    const project = projects.find((p) => p.id === repo);
    const status = statusRes.data;
    const snapshots = snapshotsRes.data;
    const branches = status?.branches ?? snapshots?.branches ?? [];
    const branchNames = branches.map((b) => b.name);
    const history = snapshots?.snapshots ?? [];

    const main = branches.find((b) => b.name === "main")?.name;
    const current = branches.find((b) => b.name === status?.status.branch)?.name ?? branches[0]?.name;
    const other = branches.find((b) => b.name !== main)?.name;
    const latest = history[0]?.id;

    const defaultBranch = status?.status.branch ?? main ?? current ?? "main";
    const defaultBase = client.demoRefs?.base ?? (main && other ? main : history[1]?.id ?? latest ?? defaultBranch);
    const comparisonBranch = main && other ? (current !== main ? current : other) : current;
    const defaultHead = client.demoRefs?.head ?? (
      mode === "local" && !(main && other)
        ? latest ?? defaultBranch
        : comparisonBranch ?? latest ?? defaultBranch
    );

    const role = project?.role ?? (mode === "local" || mode === "standalone" ? "admin" : undefined);
    const writable = !staticDemo && (mode === "local" || role === "write" || role === "admin");
    const isRepoAdmin = !staticDemo && (mode === "local" || mode === "standalone" || role === "admin" || Boolean(session?.user.admin));

    return {
      repo,
      project,
      status,
      snapshots,
      branches,
      branchNames,
      defaultBranch,
      defaultBase,
      defaultHead,
      role,
      canWrite: writable,
      isRepoAdmin,
      version,
      loading: statusRes.loading || snapshotsRes.loading,
      error: statusRes.error || snapshotsRes.error,
      refresh,
    };
  }, [
    repo,
    projects,
    statusRes.data,
    statusRes.loading,
    statusRes.error,
    snapshotsRes.data,
    snapshotsRes.loading,
    snapshotsRes.error,
    client.demoRefs,
    mode,
    staticDemo,
    session?.user.admin,
    version,
    refresh,
  ]);

  return <RepoContext.Provider value={value}>{children}</RepoContext.Provider>;
};

export function useRepo(): RepoContextValue {
  const context = useContext(RepoContext);
  if (!context) throw new Error("RepoProvider is missing.");
  return context;
}

export function useOptionalRepo(): RepoContextValue | null {
  return useContext(RepoContext);
}
