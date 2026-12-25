import { useCallback, useEffect, useState } from "react";
import { useConfirm } from "../../components/ui/Dialog";
import type { ApiClient, Project, ProjectList, Session } from "../../core/api";
import { canWrite, type Comparison } from "../../core/registry";
import { useResource } from "../../core/useResource";
import { registry } from "../../plugins";
import type { ThemeSpec } from "../../themes";
import { ShareOffset } from "../../components/ui/Timestamp";
import type { RepoStatusPayload } from "../../types";
import { CodeEditor } from "./Viewers";

export interface FileTabProps {
  client: ApiClient;
  repo: string;
  theme: ThemeSpec;
  rev: string;
  path: string;
  comparison: Comparison;
  status?: RepoStatusPayload;
  version?: number;
  session?: Session;
  mode?: ProjectList["mode"];
  role?: Project["role"];
  refreshMetadata: () => void;
  openFile?: (rev: string, path: string) => void;
  onDirty: (dirty: boolean) => void;
}

export function FileTab(props: FileTabProps) {
  const { client, repo, theme, rev, path, comparison, status, version, refreshMetadata, openFile, onDirty } = props;
  const confirm = useConfirm();
  const load = useCallback(() => client.file(repo, rev, path), [client, repo, rev, path, version]);
  const { data, error } = useResource(load);
  const [viewer, setViewer] = useState("");
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");
  const [dirty, setDirty] = useState(false);
  const [branch, setBranch] = useState("");
  const [message, setMessage] = useState("");
  const [notice, setNotice] = useState("");
  const [committedRev, setCommittedRev] = useState("");
  const [saveError, setSaveError] = useState("");
  const [busy, setBusy] = useState(false);
  const writable = Boolean(client.mutate && canWrite(props));
  const branches = status?.branches.filter((ref) => ref.target === data?.rev) ?? [];
  const target = branches.find((ref) => ref.name === branch)?.name ||
    branches.find((ref) => ref.name === comparison.head)?.name ||
    branches.find((ref) => ref.is_current)?.name || branches[0]?.name || "";
  const lock = status?.status.locks.find((entry) => entry.path === path);

  useEffect(() => {
    if (!dirty) return;
    const prevent = (event: BeforeUnloadEvent) => event.preventDefault();
    window.addEventListener("beforeunload", prevent);
    return () => window.removeEventListener("beforeunload", prevent);
  }, [dirty]);

  function reset() {
    setEditing(false);
    setDirty(false);
    onDirty(false);
  }

  async function save() {
    if (!data || !client.mutate || !writable || busy || !dirty || !target || !message.trim()) return;
    setBusy(true);
    setSaveError("");
    try {
      const result = await client.mutate<{ snapshot_id: string }>(repo, "commits", {
        branch: target, parent: data.rev, changes: [{ path, text: draft }], message: message.trim(),
      });
      reset();
      setMessage("");
      setCommittedRev(result.snapshot_id);
      setNotice(`Committed as ${result.snapshot_id.slice(0, 12)}. This tab still shows the original snapshot.`);
      refreshMetadata();
    } catch (error) {
      setSaveError(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  async function changeLock(unlock: boolean) {
    if (busy || !writable) return;
    setBusy(true);
    setSaveError("");
    try {
      await client.mutate!(repo, unlock ? `locks?path=${encodeURIComponent(path)}` : "locks",
        unlock ? undefined : { path }, unlock ? "DELETE" : "POST");
      setNotice(unlock ? "File unlocked." : "File locked.");
      refreshMetadata();
    } catch (error) {
      setSaveError(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  if (!data) return <p className="page-container" role={error ? "alert" : "status"}>{error ?? "Loading file…"}</p>;
  const resource = { type: "file" as const, rev: data.rev, path, file: data };
  const viewers = registry.matchViewers(resource);
  const active = viewers.find((item) => item.id === viewer) ?? viewers[0];
  return (
    <section className="file-view">
      <div className="file-toolbar section-panel-head">
        <span className="file-toolbar-path mono" title={`${path} · ${data.rev}`}>{path} <span>{data.rev.slice(0, 10)}</span></span>
        <div className="file-toolbar-actions">
          {viewers.length > 1 && !editing && <select aria-label="File viewer" className="ref-select" value={active.id}
            onChange={(event) => setViewer(event.target.value)}>
            {viewers.map(({ id, title }) => <option key={id} value={id}>{title}</option>)}
          </select>}
          {writable && !editing && ["text", "yaml", "markdown"].includes(data.kind) &&
            <button type="button" className="btn btn-sm" onClick={() => { setEditing(true); setNotice(""); setCommittedRev(""); setSaveError(""); }}>Edit</button>}
          {writable && !editing && ["stl", "ply", "obj", "ugrid", "binary", "image", "parquet"].includes(data.kind) &&
            <><button type="button" className="btn btn-sm" disabled={busy || !status || Boolean(lock)} onClick={() => void changeLock(false)}>Lock</button>
             <button type="button" className="btn btn-sm" disabled={busy || !lock || (lock.owner !== props.session?.user.username && props.role !== "admin")}
              onClick={() => void changeLock(true)}>Unlock</button></>}
        </div>
      </div>
      {saveError && <p className="file-content" role="alert">{saveError}</p>}
      {notice && <div className="file-content"><div role="status">{notice}</div>
        {committedRev && <button type="button" className="btn btn-sm" onClick={() => openFile?.(committedRev, path)}>Open committed file</button>}
      </div>}
      {editing ? (
        <>
          <form className="file-content account-row" onSubmit={(event) => { event.preventDefault(); void save(); }}>
            <label>Target branch <select className="ref-select" aria-label="Commit branch" value={target} onChange={(event) => setBranch(event.target.value)}>
              {!branches.length && <option value="">No branch at this snapshot</option>}
              {branches.map(({ name }) => <option key={name}>{name}</option>)}
            </select></label>
            <label>Commit message <input value={message} onChange={(event) => setMessage(event.target.value)} required maxLength={4096} /></label>
            <ShareOffset disabled={busy} />
            <button type="submit" className="btn btn-primary" disabled={busy || !dirty || !target || !message.trim()}>Commit</button>
            <button type="button" className="btn" disabled={busy} onClick={async () => {
              if (!dirty || await confirm({ title: "Discard changes?", message: "Discard unsaved edits to this file?", confirmLabel: "Discard", danger: true })) reset();
            }}>Cancel edit</button>
          </form>
          {status && !branches.length && <p className="file-content">Open the file from a current branch tip to commit changes.</p>}
          <CodeEditor file={data} path={path} onChange={(value, changed) => {
            setDraft(value); setDirty(changed); onDirty(changed);
          }} />
        </>
      ) : active && <active.component client={client} repo={repo} resource={resource} theme={theme} />}
    </section>
  );
}
