import { useCallback, useState, type FormEvent } from "react";
import { useConfirm } from "../../components/ui/Dialog";
import type { ApiClient, Project, ProjectList } from "../../core/api";
import type { Comparison } from "../../core/registry";
import { useResource } from "../../core/useResource";
import { isPendingMerge, PendingMergePanel } from "../../pages/refs/PendingMergePanel";
import type { ThemeSpec } from "../../themes";
import type { BranchInfo } from "../../types";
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
  hasBranchList?: boolean;
}

export function BranchActions(host: BranchActionsProps) {
  const { client, repo, branches, comparison, version, refreshMetadata, role, mode, selectHead, replaceRef, hasBranchList } = host;
  const confirm = useConfirm();
  const [target, setTarget] = useState("");
  const [strategy, setStrategy] = useState("default");
  const [newName, setNewName] = useState("");
  const [source, setSource] = useState("");
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");
  const [busy, setBusy] = useState(false);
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

  const conflicted = isPendingMerge(pending.data);
  return (
    <section className="section-panel account-form">
      <h2 className="section-panel-title">{hasBranchList ? "Create or merge" : "Branch operations"}</h2>
      <form className="account-row" onSubmit={(event) => void create(event)}>
        <label>Branch name<input name="branchName" required /></label>
        <button className="btn" type="submit" disabled={busy || !comparison.head}>Create from head</button>
      </form>
      {!comparison.head && <p>Commit a snapshot before creating a branch.</p>}
      <div className="account-row">
        <label>Target branch<select className="ref-select" value={branch} disabled={!branches.length} onChange={(event) => { setTarget(event.target.value); }}>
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
        {!hasBranchList && <button className="btn" type="button" disabled={busy || pending.loading || !branch || conflicted || targetProtected ||
          branches.some(({ name, is_current }) => name === branch && is_current)} onClick={async () => {
          if (!await confirm({ title: "Delete branch", message: `Delete branch "${branch}"?`, confirmLabel: "Delete", danger: true })) return;
          if (await mutate(`branches?name=${encodeURIComponent(branch)}`, "DELETE")) {
            const next = branches.find(({ is_current }) => is_current) ?? branches.find(({ name }) => name !== branch);
            if (next && (comparison.base === branch || comparison.head === branch)) replaceRef?.(branch, next.name);
            setTarget("");
            setNotice(`Deleted ${branch}.`);
          }
        }}>Delete branch</button>}
      </div>
      {!hasBranchList && <form className="account-row" onSubmit={async event => {
        event.preventDefault();
        if (await mutate("branches/rename", "POST", { old: branch, new: newName })) {
          replaceRef?.(branch, newName);
          setTarget(newName);
          setNewName("");
        }
      }}>
        <label>New name for {branch}<input value={newName} required onChange={e => setNewName(e.target.value)} /></label>
        <button className="btn" disabled={!branch || targetProtected || conflicted || busy}>Rename branch</button>
      </form>}
      {targetProtected && <p>Only project administrators can update {branch}.</p>}
      {(error || pending.error) && <span role="alert">{error || pending.error}</span>}
      {notice && <span role="status">{notice}</span>}
      {conflicted && !hasBranchList && <PendingMergePanel key={branch} client={client} repo={repo} theme={host.theme}
        branch={branch} pending={pending.data} refreshMetadata={refreshMetadata} onNotice={setNotice} />}
    </section>
  );
}
