import { Suspense, useCallback, useEffect, useState } from "react";
import { useConfirm } from "../../components/ui/Dialog";
import { PluginBoundary } from "../../components/ui/PluginBoundary";
import type { ApiClient, Project, ProjectList, Session } from "../../core/api";
import { isGlb, type FormatReport } from "../../core/formatPreview";
import { canWrite, type Comparison, type DescriptorViewer } from "../../core/registry";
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
  const viewer = props.client.formatReport && registry.matchDescriptorViewer(props.path);
  if (viewer) return <DescriptorFileTab key={JSON.stringify([props.repo, props.rev, props.path])}
    {...props} viewer={viewer} />;
  return <CompleteFileTab {...props} />;
}

function DescriptorFileTab(props: FileTabProps & { viewer: DescriptorViewer }) {
  const { client, repo, rev, path, viewer } = props;
  const [result, setResult] = useState<{ report?: FormatReport; error?: string }>({});
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    void client.formatReport!(repo, rev, path, signal).then(
      (report) => { if (!signal.aborted) setResult({ report }); },
      (error: unknown) => { if (!signal.aborted) setResult({ error: error instanceof Error ? error.message : String(error) }); },
    );
    return () => controller.abort();
  }, [client, repo, rev, path]);
  return <CompleteFileTab {...props} descriptor={{ viewer, ...result }} />;
}

interface DescriptorState {
  viewer: DescriptorViewer;
  report?: FormatReport;
  error?: string;
}

function CompleteFileTab(props: FileTabProps & { descriptor?: DescriptorState }) {
  const { client, repo, theme, rev, path, comparison, status, version, refreshMetadata, openFile, onDirty } = props;
  const confirm = useConfirm();
  const [showOriginal, setShowOriginal] = useState(false);
  const { descriptor } = props;
  const report = descriptor?.report;
  const pinned = report?.snapshot ?? rev;
  const unknownSource = report && !report.format_id && !report.candidates.length
    && !isGlb(path) && /\.(?:msh|dat)$/i.test(path);
  const showingDescriptor = descriptor && !showOriginal && !unknownSource;
  const load = useCallback(() => client.file(repo, pinned, path), [client, repo, pinned, path, version]);
  const { data, error } = useResource(showingDescriptor ? null : load);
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
  const heldByOther = lock && lock.owner !== props.session?.user.username && props.role !== "admin";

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

  const resource = data && { type: "file" as const, rev: data.rev, path, file: data };
  const viewers = resource ? registry.matchViewers(resource) : [];
  const active = viewers.find((item) => item.id === viewer) ?? viewers[0];
  const DescriptorViewer = descriptor?.viewer.component;
  const shownRev = data?.rev ?? pinned;
  const download = descriptor && (report || descriptor.error) ? client.fileUrl?.(repo, shownRev, path) : undefined;
  const lockable = data ? ["stl", "ply", "obj", "ugrid", "binary", "image", "parquet"].includes(data.kind) : Boolean(report);
  return (
    <section className={descriptor ? "file-view engineering-file-view" : "file-view"}>
      <div className="file-toolbar section-panel-head">
        <span className="file-toolbar-path mono" title={`${path} · ${shownRev}`}>{path} <span>{shownRev.slice(0, 10)}</span></span>
        <div className="file-toolbar-actions">
          {download && <a className="btn btn-sm" href={download} download={path.split("/").at(-1)}>Download snapshot file</a>}
          {descriptor && !unknownSource && (report || descriptor.error) && !editing &&
            <button type="button" className="btn btn-sm" onClick={() => setShowOriginal(!showOriginal)}>
              {showOriginal ? descriptor.viewer.title : "File viewers"}
            </button>}
          {viewers.length > 1 && active && !editing && <select aria-label="File viewer" className="ref-select" value={active.id}
            onChange={(event) => setViewer(event.target.value)}>
            {viewers.map(({ id, title }) => <option key={id} value={id}>{title}</option>)}
          </select>}
          {writable && !editing && data && ["text", "yaml", "markdown"].includes(data.kind) &&
            <button type="button" className="btn btn-sm" onClick={() => { setEditing(true); setNotice(""); setCommittedRev(""); setSaveError(""); }}>Edit</button>}
          {writable && !editing && lockable && !lock &&
            <button type="button" className="btn btn-sm" disabled={busy || !status} onClick={() => void changeLock(false)}>Lock</button>}
          {writable && !editing && lockable && lock &&
            <button type="button" className="btn btn-sm" disabled={busy || heldByOther} title={`Locked by ${lock.owner}`}
              onClick={() => void changeLock(true)}>Unlock</button>}
        </div>
      </div>
      {saveError && <p className="file-content" role="alert">{saveError}</p>}
      {notice && <div className="file-content"><div role="status">{notice}</div>
        {committedRev && <button type="button" className="btn btn-sm" onClick={() => openFile?.(committedRev, path)}>Open committed file</button>}
      </div>}
      {editing && data ? (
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
      ) : showingDescriptor ? (
        report && DescriptorViewer
          ? <PluginBoundary name="engineering preview">
              <Suspense fallback={<p className="file-content" role="status">Loading engineering preview…</p>}>
                <DescriptorViewer client={client} repo={repo} resource={{ type: "file-descriptor", report }} theme={theme} />
              </Suspense>
            </PluginBoundary>
          : <p className="file-content" role={descriptor.error ? "alert" : "status"}>{descriptor.error ?? "Inspecting snapshot file…"}</p>
      ) : active && resource ? <active.component client={client} repo={repo} resource={resource} theme={theme} />
        : <p className="file-content" role={error ? "alert" : "status"}>{error ?? "Loading file…"}</p>}
    </section>
  );
}
