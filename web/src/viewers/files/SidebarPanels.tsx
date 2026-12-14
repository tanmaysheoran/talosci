import { useCallback, useMemo, useState, type FormEvent } from "react";
import { Icon } from "../../components/Icon";
import { canWrite, type SidebarProps } from "../../core/registry";
import { useResource } from "../../core/useResource";

interface Directory {
  directories: Map<string, Directory>;
  files: { name: string; path: string }[];
}

function newDirectory(): Directory {
  return { directories: new Map(), files: [] };
}

function treeOf(paths: readonly { path: string }[]): Directory {
  const root = newDirectory();
  for (const { path } of paths) {
    const parts = path.split("/");
    const name = parts.pop()!;
    let parent = root;
    for (const part of parts) {
      let child = parent.directories.get(part);
      if (!child) parent.directories.set(part, child = newDirectory());
      parent = child;
    }
    parent.files.push({ name, path });
  }
  return root;
}

function Folder({ tree, open, activePath }: { tree: Directory; open: (path: string) => void; activePath?: string }) {
  return (
    <ul className="file-tree">
      {[...tree.directories].map(([name, children]) => (
        <li key={`dir:${name}`}><details><summary>
          <Icon name="chevron" size={11} /><Icon name="folder" size={15} /><span>{name}</span>
        </summary><Folder tree={children} open={open} activePath={activePath} /></details></li>
      ))}
      {tree.files.map(({ name, path }) => (
        <li key={path}><button type="button" onClick={() => open(path)} title={path} aria-current={activePath === path ? "true" : undefined}>
          <Icon name="file" size={15} /><span>{name}</span>
        </button></li>
      ))}
    </ul>
  );
}

export function FilesPanel(host: SidebarProps) {
  const { client, repo, comparison, openFile, activeFile, version, status, refreshMetadata } = host;
  const [ref, setRef] = useState("");
  const [draft, setDraft] = useState("");
  const [request, setRequest] = useState(0);
  const [adding, setAdding] = useState(false);
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState("");
  const rev = ref || comparison.head || "HEAD";
  const load = useCallback(() => client.tree(repo, rev), [client, repo, rev, version, request]);
  const { data, error, loading } = useResource(load, rev);
  const tree = useMemo(() => treeOf(data?.entries ?? []), [data]);
  const snapshot = data?.rev;
  const branchName = rev === "HEAD" ? status?.status.branch : rev;
  const branch = status?.branches.find(({ name }) => name === branchName);
  const virginBranch = branchName === status?.status.branch && status?.status.head_snapshot === null;
  const canAdd = client.mutate && canWrite(host) && branchName && data &&
    (data.rev === null ? virginBranch : branch?.target === data.rev);

  function select(event: FormEvent) {
    event.preventDefault();
    setRef(draft.trim());
    setRequest((value) => value + 1);
    setAdding(false);
    setSaveError("");
  }

  async function addFile(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (!canAdd || loading || saving) return;
    const values = new FormData(event.currentTarget);
    const path = String(values.get("path")).trim();
    const message = String(values.get("message")).trim();
    if (!path || !message) {
      setSaveError("Enter a file path and commit message.");
      return;
    }
    if (data.entries.some((entry) => entry.path === path)) {
      setSaveError("This path already exists. Open the file to edit it.");
      return;
    }
    setSaving(true);
    setSaveError("");
    try {
      const result = await client.mutate!<{ snapshot_id: string }>(repo, "commits", {
        branch: branchName, parent: data.rev, changes: [{ path, text: String(values.get("content")) }], message,
      });
      setAdding(false);
      refreshMetadata();
      openFile(result.snapshot_id, path);
    } catch (error) {
      setSaveError(error instanceof Error ? error.message : String(error));
    } finally {
      setSaving(false);
    }
  }

  return (
    <>
      <div className="sidebar-panel-title"><h2>Files</h2>
        {canAdd && !adding && <button type="button" className="sidebar-action" title="Add file" aria-label="Add file"
          disabled={loading} onClick={() => setAdding(true)}><Icon name="plus" size={16} /></button>}
      </div>
      <form className="ref-form" onSubmit={select}>
        <input aria-label="Browse revision" value={draft} placeholder={comparison.head || "HEAD"} disabled={saving}
          onChange={(event) => setDraft(event.target.value)} autoCapitalize="none" autoCorrect="off" spellCheck={false}
          enterKeyHint="go" />
        <button type="submit" className="btn btn-sm" disabled={saving}>Browse</button>
      </form>
      {error && <p className="sidebar-message" role="alert">{error}</p>}
      {loading && <p className="sidebar-message" role="status">Loading files…</p>}
      {snapshot && data.entries.length > 0 && <Folder tree={tree} open={(path) => openFile(snapshot, path)}
        activePath={activeFile?.rev === snapshot ? activeFile?.path : undefined} />}
      {data && !loading && !data.entries.length &&
        <p className="sidebar-message" role="status">{data.rev === null ? "This project has no commits yet." : "No files at this revision."}
          {data.rev === null && canAdd && " Use + to add the first file."}
        </p>}
      {canAdd && adding && <form className="account-form new-file-form" onSubmit={addFile}>
        <label>File path<input name="path" placeholder="README.md" autoFocus required disabled={saving}
          autoCapitalize="none" autoCorrect="off" spellCheck={false} /></label>
        <label>File contents<textarea name="content" rows={5} disabled={saving} /></label>
        <label>Commit message<input name="message" required maxLength={4096} disabled={saving} /></label>
        <div className="account-row">
          <button type="submit" className="btn btn-sm btn-primary" disabled={saving || loading}>{saving ? "Committing…" : "Commit file"}</button>
          <button type="button" className="btn btn-sm" disabled={saving} onClick={() => { setAdding(false); setSaveError(""); }}>Cancel</button>
        </div>
        {saveError && <p role="alert">{saveError}</p>}
      </form>}
    </>
  );
}

export function BranchesPanel({ status, comparison, selectComparison }: SidebarProps) {
  return (
    <>
      <div className="sidebar-panel-title"><h2>Branches</h2></div>
      {status?.branches.map(({ name }) => <button className="sidebar-item" type="button" key={name}
        aria-current={comparison.head === name ? "true" : undefined}
        onClick={() => selectComparison(comparison.base || name, name)}><Icon name="branch" size={15} /><span>{name}</span></button>)}
      <p className="sidebar-message" role="status" hidden={Boolean(status?.branches.length)}>{status ? "No branches yet." : "Loading branches…"}</p>
    </>
  );
}

export function ChangesPanel({ client, repo, comparison, openFile, mode, version }: SidebarProps) {
  const load = useCallback(async () => {
    if (mode === "local") {
      const { status } = await client.status(repo);
      const paths = new Map<string, string>();
      for (const path of status.untracked) paths.set(path, "untracked");
      for (const path of status.modified) paths.set(path, "modified");
      for (const path of status.deleted) paths.set(path, "deleted");
      for (const { path, op } of status.staged) paths.set(path, `staged · ${op}`);
      return { files: Array.from(paths, ([path, status]) => ({ path, status })), head: null, base: null };
    }
    if (!comparison.base || !comparison.head) return { files: [], head: null, base: null };
    const diff = await client.diff(repo, comparison.base, comparison.head);
    return { files: diff.files, head: diff.head_snapshot.id, base: diff.base_snapshot.id };
  }, [client, repo, comparison.base, comparison.head, mode, version]);
  const { data, loading, error } = useResource(load);
  return (
    <>
      <div className="sidebar-panel-title"><h2>Changes</h2></div>
      {data?.files.map(({ path, status }) => {
        const ref = status === "removed" || status === "deleted" ? data.base : data.head;
        return ref ? (
          <button className="sidebar-item" type="button" key={path} onClick={() => openFile(ref, path)}>
            <Icon name="file" size={15} /><span>{path}<small>{status}</small></span>
          </button>
        ) : <div className="sidebar-item" key={path}><Icon name="file" size={15} /><span>{path}<small>{status}</small></span></div>;
      })}
      {!data?.files.length && <p className="sidebar-message" role={error ? "alert" : "status"}>{error ?? (loading ? "Loading changes…" : "No changes.")}</p>}
    </>
  );
}
