import { useCallback, useState, type FormEvent } from "react";
import { useConfirm } from "../../components/ui/Dialog";
import { Viewport3D } from "../../components/cad/Viewport3D";
import type { ApiClient, Project, ProjectList } from "../../core/api";
import type { Comparison } from "../../core/registry";
import { useMeshPair } from "../../core/useMeshPair";
import { useResource } from "../../core/useResource";
import type { ThemeSpec } from "../../themes";
import type { BranchInfo } from "../../types";
import { MeshMergeReview } from "./MeshMergeReview";
import type { PendingMergeState } from "./meshMergeTypes";

type PendingMerge = PendingMergeState;

export interface BranchActionsProps {
  client: ApiClient;
  repo: string;
  theme: ThemeSpec;
  branches: BranchInfo[];
  comparison: Comparison;
  version?: number;
  role?: Project["role"];
  mode?: ProjectList["mode"];
  refreshMetadata: () => void;
  selectHead?: (head: string) => void;
  replaceRef?: (ref: string, replacement: string) => void;
}

function ConflictPreview({
  client,
  repo,
  theme,
  merge,
  path,
}: Pick<BranchActionsProps, "client" | "repo" | "theme"> & { merge: PendingMerge; path: string }) {
  const { baseMesh, headMesh, loading, viewKey, control, error, reload } =
    useMeshPair(client, repo, merge.parent!, merge.source!, path);
  const [expanded, setExpanded] = useState(false);
  return <div className="file-viewport">
    <Viewport3D key={path} baseMesh={baseMesh} headMesh={headMesh}
      meshDiff={null} geometryCheck={null} meshPath={path} baseLabel="Ours" headLabel="Theirs"
      viewKey={viewKey} preview={control} loadError={error} onRetryLoad={reload}
      loading={loading} expanded={expanded} onToggleExpand={() => setExpanded(!expanded)} theme={theme} initialMode="split" />
  </div>;
}

export function BranchActions(host: BranchActionsProps) {
  const { client, repo, branches, comparison, version, refreshMetadata, role, mode, selectHead, replaceRef } = host;
  const confirm = useConfirm();
  const [target, setTarget] = useState("");
  const [strategy, setStrategy] = useState("default");
  const [newName, setNewName] = useState("");
  const [resolution, setResolution] = useState<{ path: string; text: string } | null>(null);
  const [source, setSource] = useState("");
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
  const [preview, setPreview] = useState("");
  const branch = branches.find(({ name }) => name === target)?.name ||
    branches.find(({ name }) => name === comparison.head)?.name || branches[0]?.name || "";
  const sourceName = branches.find(({ name }) => name === source)?.name || "";
  const query = `merge?branch=${encodeURIComponent(branch)}`;
  const load = useCallback(() => client.repoData!<PendingMerge>(repo, query), [client, repo, query, version]);
  const pending = useResource(branch && client.repoData ? load : null, query);
  const targetProtected = mode === "server" && role !== "admin" && (branch === "main" || branch === "master");

  async function mutate<T>(endpoint: string, method: string, body?: unknown): Promise<T | undefined> {
    setError("");
    setNotice("");
    setBusy(true);
    try {
      const result = await client.mutate!<T>(repo, endpoint, body, method);
      refreshMetadata();
      return result;
    } catch (error) {
      setError(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  async function create(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || !comparison.head) return;
    const form = event.currentTarget;
    const name = String(new FormData(form).get("branchName")).trim();
    if (!name) { setError("Enter a branch name."); return; }
    const result = await mutate<{ name: string }>("branches", "POST", { name, start: comparison.head });
    if (result) { form.reset(); setTarget(result.name); selectHead?.(result.name); setNotice(`Created ${result.name}.`); }
  }

  const conflicted = pending.data?.status === "conflict" || Boolean(pending.data?.pending);
  const reviewVersion = pending.data?.operation_id
    ? { operation_id: pending.data.operation_id, expected_generation: pending.data.generation }
    : {};
  const ordinaryConflicts = (pending.data?.conflicts ?? []).filter(
    (c) => !(pending.data?.mesh_merge && c.kind === "binary:mesh.openfoam"),
  );
  return (
    <section className="section-panel account-form">
      <h2>Branch operations</h2>
      <form className="account-row" onSubmit={(event) => void create(event)}>
        <label>Branch name<input name="branchName" required /></label>
        <button className="btn" type="submit" disabled={busy || !comparison.head}>Create from head</button>
      </form>
      {!comparison.head && <p>Commit a snapshot before creating a branch.</p>}
      <div className="account-row">
        <label>Target branch<select className="ref-select" value={branch} disabled={!branches.length} onChange={(event) => { setTarget(event.target.value); setPreview(""); setResolution(null); }}>
          {branches.map(({ name }) => <option key={name}>{name}</option>)}
        </select></label>
        <label>Source branch<select className="ref-select" value={sourceName} disabled={branches.length < 2} onChange={(event) => setSource(event.target.value)}>
          <option value="">Select source</option>{branches.map(({ name }) => <option key={name}>{name}</option>)}
        </select></label>
        <label>Merge strategy<select className="ref-select" value={strategy} onChange={e => setStrategy(e.target.value)}>
          <option value="default">Automatic</option><option value="ff-only">Fast-forward only</option>
          <option value="no-ff">Create merge snapshot</option><option value="squash">Squash and commit</option>
        </select></label>
        <button className="btn" type="button" disabled={busy || pending.loading || !sourceName || !branch || sourceName === branch ||
          conflicted || targetProtected} onClick={async () => {
          const result = await mutate<PendingMerge>("merge", "POST", { branch, source: sourceName, strategy });
          if (result && result.status !== "conflict") setNotice(`Merge: ${result.status.replaceAll("_", " ")}.`);
        }}>Merge</button>
        <button className="btn" type="button" disabled={busy || pending.loading || !branch || conflicted || targetProtected ||
          branches.some(({ name, is_current }) => name === branch && is_current)} onClick={async () => {
          if (!await confirm({ title: "Delete branch", message: `Delete branch "${branch}"?`, confirmLabel: "Delete", danger: true })) return;
          if (await mutate(`branches?name=${encodeURIComponent(branch)}`, "DELETE")) {
            const next = branches.find(({ is_current }) => is_current) ?? branches.find(({ name }) => name !== branch);
            if (next && (comparison.base === branch || comparison.head === branch)) replaceRef?.(branch, next.name);
            setTarget("");
            setNotice(`Deleted ${branch}.`);
          }
        }}>Delete branch</button>
      </div>
      <form className="account-row" onSubmit={async event => {
        event.preventDefault();
        if (await mutate("branches/rename", "POST", { old: branch, new: newName })) {
          replaceRef?.(branch, newName);
          setTarget(newName);
          setNewName("");
        }
      }}>
        <label>New name for {branch}<input value={newName} required onChange={e => setNewName(e.target.value)} /></label>
        <button className="btn" disabled={!branch || targetProtected || conflicted || busy}>Rename branch</button>
      </form>
      {targetProtected && <p>Only project administrators can update {branch}.</p>}
      {(error || pending.error) && <span role="alert">{error || pending.error}</span>}
      {notice && <span role="status">{notice}</span>}
      {conflicted && <div className="account-form">
        {pending.data?.operation_id && (
          <MeshMergeReview
            client={client}
            repo={repo}
            branch={branch}
            theme={host.theme}
            pending={pending.data}
            ordinaryConflictCount={ordinaryConflicts.length}
            onUpdated={refreshMetadata}
          />
        )}
        {ordinaryConflicts.length > 0 && <h3>Resolve merge conflicts</h3>}
        {ordinaryConflicts.map(({ path, kind, text }) => <div className="account-row" key={path}>
          <span>{path} · {kind}</span>
          {path.toLowerCase().endsWith(".stl") && <button type="button" className="btn" onClick={() => setPreview(preview === path ? "" : path)}>Compare meshes</button>}
          {!/^binary/.test(kind) && <button type="button" className="btn" disabled={busy}
            onClick={async () => {
              try {
                if (typeof text === "string") {
                  setResolution({ path, text });
                } else {
                  const file = await client.file(repo, pending.data!.parent!, path);
                  setResolution({ path, text: await file.data.text() });
                }
              } catch (err) { setError(String(err)); }
            }}>Edit resolution</button>}
          {resolution?.path === path && <label>Resolved contents
            <textarea rows={10} value={resolution.text} onChange={e => setResolution({ path, text: e.target.value })} />
            <button type="button" className="btn" disabled={busy} onClick={async () => {
              if (await mutate("resolve", "POST", { branch, path, side: "manual", text: resolution.text, ...reviewVersion })) {
                setResolution(null);
              }
            }}>Save resolution</button>
          </label>}
          {(["ours", "theirs"] as const).map((side) => <button type="button" className="btn" key={side} disabled={busy}
            onClick={() => void mutate("resolve", "POST", { branch, path, side, ...reviewVersion })}>Choose {side}</button>)}
        </div>)}
        {pending.data && ordinaryConflicts.some(({ path }) => path === preview) &&
          <ConflictPreview {...host} merge={pending.data} path={preview} />}
        {!pending.data?.operation_id && <div className="account-row">
          <button type="button" className="btn btn-primary" disabled={busy || Boolean(ordinaryConflicts.length)} onClick={async () => {
            if (await mutate(query, "PUT")) setNotice("Merged successfully.");
          }}>Finish merge</button>
          <button type="button" className="btn" disabled={busy} onClick={() => void mutate(query, "DELETE")}>Cancel merge</button>
        </div>}
      </div>}
    </section>
  );
}
