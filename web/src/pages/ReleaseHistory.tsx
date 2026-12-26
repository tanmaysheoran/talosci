import { useCallback, useState } from "react";
import { Link } from "react-router";
import { treePath } from "../app/paths";
import { useRepo } from "../app/RepoContext";
import { useSession } from "../app/SessionContext";
import { useConfirm } from "../components/ui/Dialog";
import { useNotice } from "../components/ui/Notice";
import { SortHeader } from "../components/ui/SortHeader";
import { Timestamp } from "../components/ui/Timestamp";
import { tagMenu, type Tag } from "../core/actions/tagActions";
import { parseAuthor } from "../core/author";
import { sortRows, useSort } from "../core/sorting";
import { useResource } from "../core/useResource";
import { useRefCommands } from "./refs/useRefCommands";
import { useRowMenu } from "./refs/useRowMenu";

interface Movement {
  id: number;
  reference: string;
  operation: string;
  actor: string;
  old_snapshot: string | null;
  new_snapshot: string | null;
  timestamp: string;
}

function useSubmit() {
  const refs = useRefCommands();
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const submit = async (endpoint: string, body: object): Promise<boolean> => {
    if (busy) return false;
    setBusy(true);
    setError("");
    try {
      await refs.send(endpoint, body);
      return true;
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
      return false;
    } finally {
      setBusy(false);
    }
  };
  return { error, busy, submit };
}

export function ReleaseTags() {
  const { repo, version, isRepoAdmin, defaultBranch } = useRepo();
  const { client } = useSession();
  const refs = useRefCommands();
  const confirm = useConfirm();
  const notify = useNotice();
  const { error, busy, submit } = useSubmit();
  const [revision, setRevision] = useState(defaultBranch || "HEAD");
  const tags = useResource(useCallback(() => client.repoData!<Tag[]>(repo, "tags"), [client, repo, version]), `tags:${repo}`);
  const { sort, toggle } = useSort("tags", { column: "name", direction: "asc" });
  const rows = sortRows(tags.data ?? [], sort, {
    name: (tag) => tag.name,
    snapshot: (tag) => tag.target,
    annotation: (tag) => tag.annotation?.message || undefined,
    creator: (tag) => tag.annotation?.creator,
    created: (tag) => tag.annotation ? Date.parse(tag.annotation.created_at) : undefined,
  });

  const remove = async (name: string) => {
    if (!await confirm({ title: "Delete tag", message: `Delete ${name}?`, confirmLabel: "Delete", danger: true })) return;
    await refs.send(`tags?name=${encodeURIComponent(name)}`, undefined, "DELETE");
    notify(`Deleted tag ${name}.`);
  };

  const list = useRowMenu({
    rows,
    idOf: (tag) => tag.name,
    nameOf: (tag) => tag.name,
    plural: "tags",
    build: (picked) => tagMenu(picked, { ...refs.permissions, canDelete: refs.permissions.canWrite && isRepoAdmin }, { ...refs, remove }),
    onOpen: (tag) => refs.openFiles(tag.name),
  });
  const header = { sort, onToggle: toggle };

  return (
    <section className="section-panel">
      <div className="section-panel-head">
        <h2 className="section-panel-title refs-title">Release tags ({tags.data?.length ?? 0})</h2>
      </div>
      {(error || tags.error) && <p className="form-error refs-note" role="alert">{error || tags.error}</p>}
      {tags.data?.length === 0 && <p className="muted refs-note">No release tags yet.</p>}
      {rows.length > 0 && (
        <div className="table-scroll">
          <table className="data-table refs-table" role="grid" aria-multiselectable="true" aria-label="Tags">
            <thead>
              <tr>
                <SortHeader column="name" label="Name" {...header} />
                <SortHeader column="snapshot" label="Snapshot" className="col-fit" {...header} />
                <SortHeader column="annotation" label="Annotation" className="refs-extra" {...header} />
                <SortHeader column="creator" label="Creator" className="col-fit refs-extra" {...header} />
                <SortHeader column="created" label="Created" className="col-fit refs-extra" {...header} />
                <th className="col-menu" aria-label="Actions" />
              </tr>
            </thead>
            <tbody>
              {rows.map((tag) => (
                <tr key={tag.name} {...list.rowProps(tag.name)}>
                  <td className="mono refs-name"><Link className="table-link" to={treePath(repo, tag.target)}>{tag.name}</Link></td>
                  <td className="col-fit mono">{tag.target.slice(0, 12)}</td>
                  <td className="refs-clip refs-extra" title={tag.annotation?.message}>{tag.annotation?.message || "—"}</td>
                  <td className="col-fit muted refs-extra">{tag.annotation ? parseAuthor(tag.annotation.creator).name : "—"}</td>
                  <td className="col-fit muted refs-extra">{tag.annotation ? <Timestamp value={tag.annotation.created_at} /> : "—"}</td>
                  <td className="col-menu">{list.button(tag.name, `Actions for tag ${tag.name}`)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {refs.permissions.canWrite && (
        <form className="account-form refs-form" onSubmit={async (event) => {
          event.preventDefault();
          const form = event.currentTarget;
          const fields = new FormData(form);
          if (await submit("tags", { name: fields.get("name"), revision, message: fields.get("message") || null })) form.reset();
        }}>
          <label>Tag name<input name="name" required /></label>
          <label>Revision<input required value={revision} onChange={(event) => setRevision(event.target.value)} /></label>
          <label>Annotation<input name="message" placeholder="Optional" /></label>
          <button className="btn" disabled={busy}>Create tag</button>
        </form>
      )}
    </section>
  );
}

export function RecoveryHistory() {
  const { repo, version, defaultBranch } = useRepo();
  const { client } = useSession();
  const refs = useRefCommands();
  const { error, busy, submit } = useSubmit();
  const [snapshot, setSnapshot] = useState(defaultBranch || "HEAD");
  const load = useCallback(() => client.repoData!<Movement[]>(repo, "reflog"), [client, repo, version]);
  const log = useResource(refs.permissions.canWrite ? load : null, `reflog:${repo}`);
  if (!refs.permissions.canWrite) return null;

  return (
    <details className="section-panel refs-recovery">
      <summary>Recovery history</summary>
      {(error || log.error) && <p className="form-error refs-note" role="alert">{error || log.error}</p>}
      <p className="muted refs-note">To recover a previous tip, create a branch from its snapshot before retention expires.</p>
      <div className="table-scroll">
        <table className="data-table refs-table mono">
          <thead>
            <tr><th>Reference</th><th>Operation</th><th>Previous tip</th><th className="refs-extra">New tip</th><th className="refs-extra">Actor</th><th className="refs-extra">Time</th></tr>
          </thead>
          <tbody>
            {log.data?.map((item) => (
              <tr key={item.id}>
                <td className="refs-name">{item.reference}</td>
                <td>{item.operation}</td>
                <td>
                  {item.old_snapshot && (
                    <button type="button" className="btn btn-sm mono" title="Use as snapshot" onClick={() => setSnapshot(item.old_snapshot!)}>
                      {item.old_snapshot.slice(0, 12)}
                    </button>
                  )}
                </td>
                <td className="refs-extra">{item.new_snapshot?.slice(0, 12)}</td>
                <td className="refs-extra">{item.actor}</td>
                <td className="refs-extra"><Timestamp value={item.timestamp} precision="seconds" /></td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <form className="account-form refs-form" onSubmit={async (event) => {
        event.preventDefault();
        const form = event.currentTarget;
        if (await submit("branches", { name: new FormData(form).get("branch"), start: snapshot })) form.reset();
      }}>
        <label>Recovery branch<input required name="branch" /></label>
        <label>Snapshot<input required value={snapshot} onChange={(event) => setSnapshot(event.target.value)} /></label>
        <button className="btn" disabled={busy}>Recover branch</button>
      </form>
    </details>
  );
}
