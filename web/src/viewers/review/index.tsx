import { useCallback, useEffect, useRef, useState } from "react";
import { useResource } from "../../core/useResource";
import { canWrite, type TabProps } from "../../core/registry";
import { DagGraph } from "../../components/DagGraph";
import { AuditLedgerPage } from "../../pages/AuditLedgerPage";
import { BranchesPage } from "../../pages/BranchesPage";
import { DiffReviewPage } from "../../pages/DiffReviewPage";
import { BranchActions } from "./BranchActions";
import { WorkspaceEmpty } from "../../shell/WorkspaceEmpty";

export function DiffTab({ client, repo, comparison: { base, head }, theme, version, status, openFiles, floatReport }: TabProps) {
  const load = useCallback(() => client.diff(repo, base, head), [client, repo, base, head, version]);
  const { data, loading, error } = useResource(base && head ? load : null);
  if (error) return <p role="alert" className="page-container">{error}</p>;
  if (status?.status.head_snapshot === null && !head) return <WorkspaceEmpty icon="branch" title="No snapshots yet"
    action={<button type="button" className="btn btn-primary" onClick={openFiles}>Open Files</button>}>
    Open Files and add a file to create the first snapshot on {status.status.branch ?? "the current branch"}.
  </WorkspaceEmpty>;
  return <DiffReviewPage client={client} repo={repo} diff={data} loading={loading} baseRef={base} headRef={head} theme={theme} onFloatReport={floatReport} />;
}

export function DagTab(host: TabProps) {
  const { client, repo, comparison: { head }, mode, status, version, refreshMetadata } = host;
  const load = useCallback(() => client.dag(repo, head), [client, repo, head, version]);
  const { data, loading, error } = useResource(head ? load : null);
  const controller = useRef<AbortController | null>(null);
  const [stages, setStages] = useState<Record<string, string>>({});
  const [log, setLog] = useState("");
  const [running, setRunning] = useState(false);
  const [commit, setCommit] = useState(false);
  const canRun = canWrite(host);
  const isBranch = (head === "HEAD" && Boolean(status?.status.branch)) || Boolean(status?.branches.some(({ name }) => name === head));
  const commitOutputs = commit && isBranch;
  const canStart = mode === "local" ? Boolean(commitOutputs ? data?.project : status?.pipeline) : Boolean(head && data?.project);
  useEffect(() => () => controller.current?.abort(), []);

  async function startRun() {
    if (!canStart || running) return;
    const control = new AbortController();
    controller.current = control;
    setRunning(true);
    setStages({});
    setLog("Queuing pipeline…");
    try {
      await client.run(repo, "fast", (event) => {
        const stage = event.meta?.stage;
        if (typeof stage === "string" && ["stage_started", "computed", "cache_hit"].includes(event.type ?? "")) {
          setStages((previous) => ({ ...previous, [stage]: event.type! }));
        }
        setLog(event.message);
      }, control.signal, { rev: mode !== "local" || commitOutputs ? head : undefined,
        commitMessage: commitOutputs ? "Run fast pipeline" : undefined });
      if (!control.signal.aborted) refreshMetadata();
    } catch (error) {
      if (!control.signal.aborted) setLog(error instanceof Error ? error.message : String(error));
    } finally {
      if (!control.signal.aborted) setRunning(false);
    }
  }

  return <>
    {canRun && <div className="replay-controls">
      <button type="button" className="btn btn-primary" onClick={() => void startRun()} disabled={running || !canStart}>
        {running ? "Running…" : "Run fast pipeline"}
      </button>
      <label><input type="checkbox" checked={commitOutputs} disabled={running || !isBranch || !data?.project}
        onChange={(event) => setCommit(event.target.checked)} /> Commit run outputs</label>
      {!loading && !canStart && !error && <span>{!head && mode !== "local"
        ? "Commit a snapshot before running the pipeline." : "A valid talos.yaml is required to run the pipeline."}</span>}
      {canStart && !isBranch && mode !== "local" && <span>Select a branch to commit run outputs.</span>}
      {log && <span role="status">{log}</span>}
    </div>}
    {error ? <p role="alert" className="page-container">{error}</p> : <DagGraph dag={data} loading={loading} stages={stages} />}
  </>;
}

export function BranchesTab(host: TabProps) {
  const { client, repo, comparison: { base, head }, selectComparison, version } = host;
  const load = useCallback(() => client.snapshots(repo), [client, repo, version]);
  const { data, loading, error } = useResource(load, repo);
  if (error) return <p role="alert" className="page-container">{error}</p>;
  return <>
    {client.mutate && canWrite(host) &&
      <BranchActions {...host} branches={data?.branches ?? []} />}
    <BranchesPage data={data} loading={loading} baseRef={base} headRef={head}
      onSelectCompare={client.demoRefs ? undefined : selectComparison} />
  </>;
}

export function AuditTab(host: TabProps) {
  const { client, repo, refreshMetadata, comparison: { head }, mode, status, version } = host;
  const [actor, setActor] = useState("");
  const load = useCallback(() => client.audit(repo, actor), [client, repo, actor, version]);
  const { data, loading, error } = useResource(load);
  const writable = canWrite(host);
  const loadDag = useCallback(() => client.dag(repo, head), [client, repo, head, version]);
  const dag = useResource(writable && head && mode !== "local" ? loadDag : null, head);
  if (error) return <p role="alert" className="page-container">{error}</p>;
  return (
    <AuditLedgerPage
      client={client}
      repo={repo}
      rev={mode === "local" ? undefined : head}
      canRun={writable}
      canStart={mode === "local" ? Boolean(status?.pipeline) : Boolean(dag.data?.project)}
      audit={data}
      loading={loading}
      actorFilter={actor}
      onActorFilterChange={setActor}
      onRefresh={refreshMetadata}
    />
  );
}
