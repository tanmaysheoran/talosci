import { useCallback, useState } from "react";
import { Link } from "react-router";
import { treePath } from "../app/paths";
import { useRepo } from "../app/RepoContext";
import { useSession } from "../app/SessionContext";
import { useConfirm } from "../components/ui/Dialog";
import { Timestamp } from "../components/ui/Timestamp";
import { useResource } from "../core/useResource";

interface Tag {
  name: string;
  target: string;
  annotation: { creator: string; message: string; created_at: string } | null;
}

interface Movement {
  id: number;
  reference: string;
  operation: string;
  actor: string;
  old_snapshot: string | null;
  new_snapshot: string | null;
  timestamp: string;
}

export function ReleaseHistory() {
  const { repo, version, refresh, canWrite, isRepoAdmin, defaultBranch } = useRepo();
  const { client } = useSession();
  const confirm = useConfirm();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const [revision, setRevision] = useState(defaultBranch || "HEAD");
  const tags = useResource(useCallback(() => client.repoData!<Tag[]>(repo, "tags"), [client, repo, version]));
  const loadLog = useCallback(() => client.repoData!<Movement[]>(repo, "reflog"), [client, repo, version]);
  const log = useResource(canWrite ? loadLog : null);

  async function change(endpoint: string, body?: object): Promise<boolean> {
    if (!client.mutate || busy) return false;
    setBusy(true);
    setError("");
    try {
      await client.mutate(repo, endpoint, body, body ? "POST" : "DELETE");
      refresh();
      return true;
    } catch (err) {
      setError(String(err));
      return false;
    } finally {
      setBusy(false);
    }
  }

  return <section className="section-panel account-form">
    <h2>Release tags</h2>
    {(error || tags.error || log.error) && <p role="alert">{error || tags.error || log.error}</p>}
    {canWrite && <form className="account-row" onSubmit={async (event) => {
      event.preventDefault();
      const form = event.currentTarget;
      const fields = new FormData(form);
      if (await change("tags", { name: fields.get("name"), revision, message: fields.get("message") || null })) {
        form.reset();
      }
    }}>
      <label>Tag name<input name="name" required /></label>
      <label>Revision<input required value={revision} onChange={e => setRevision(e.target.value)} /></label>
      <label>Annotation<input name="message" placeholder="Optional" /></label>
      <button className="btn" disabled={busy}>Create tag</button>
    </form>}
    {tags.data?.length === 0 && <p className="muted">No release tags yet.</p>}
    {tags.data?.map(tag => <div className="account-row" key={tag.name}>
      <Link to={treePath(repo, tag.target)}>{tag.name} · {tag.target.slice(0, 12)}</Link>
      {tag.annotation && <span>{tag.annotation.message} · {tag.annotation.creator}</span>}
      {isRepoAdmin && <button className="btn btn-sm" disabled={busy} onClick={async () => {
        if (await confirm({ title: "Delete tag", message: `Delete ${tag.name}?`, confirmLabel: "Delete", danger: true })) {
          await change(`tags?name=${encodeURIComponent(tag.name)}`);
        }
      }}>Delete tag</button>}
    </div>)}
    {canWrite && <details>
      <summary>Recovery history</summary>
      <p>To recover a previous tip, copy its snapshot ID and create a branch before retention expires.</p>
      <div className="table-scroll"><table className="data-table mono">
        <thead><tr><th>Reference</th><th>Operation</th><th>Previous tip</th><th>New tip</th><th>Actor</th><th>Time</th></tr></thead>
        <tbody>{log.data?.map(item => <tr key={item.id}>
          <td>{item.reference}</td><td>{item.operation}</td>
          <td>{item.old_snapshot && <button className="btn btn-sm" title="Use as revision" onClick={() => setRevision(item.old_snapshot!)}>{item.old_snapshot.slice(0,12)}</button>}</td>
          <td>{item.new_snapshot?.slice(0,12)}</td><td>{item.actor}</td><td><Timestamp value={item.timestamp} precision="seconds" /></td>
        </tr>)}</tbody>
      </table></div>
      <form className="account-row" onSubmit={async e => {
        e.preventDefault();
        const form = e.currentTarget;
        if (await change("branches", { name: new FormData(form).get("branch"), start: revision })) {
          form.reset();
        }
      }}>
        <label>Recovery branch<input required name="branch" /></label>
        <label>Snapshot<input required value={revision} onChange={e => setRevision(e.target.value)} /></label>
        <button className="btn" disabled={busy}>Recover branch</button>
      </form>
    </details>}
  </section>;
}
