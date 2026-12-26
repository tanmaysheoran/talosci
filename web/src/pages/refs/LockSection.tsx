import { useState, type FormEvent } from "react";
import { useNavigate } from "react-router";
import { blobPath } from "../../app/paths";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { useConfirm } from "../../components/ui/Dialog";
import { useNotice } from "../../components/ui/Notice";
import { SortHeader } from "../../components/ui/SortHeader";
import { lockMenu, type FileLock, type LockPermissions } from "../../core/actions/lockActions";
import { sortRows, useSort } from "../../core/sorting";
import { useRefCommands } from "./useRefCommands";
import { useRowMenu } from "./useRowMenu";

export function LockSection() {
  const { repo, status, isRepoAdmin } = useRepo();
  const { session } = useSession();
  const refs = useRefCommands();
  const navigate = useNavigate();
  const confirm = useConfirm();
  const notify = useNotice();
  const [path, setPath] = useState("");
  const [reason, setReason] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const locks = status?.status.locks ?? [];
  const { sort, toggle } = useSort("locks", { column: "path", direction: "asc" });
  const rows = sortRows(locks, sort, {
    path: (lock) => lock.path,
    owner: (lock) => lock.owner,
    branch: (lock) => lock.branch,
    reason: (lock) => lock.reason,
  });
  const permissions: LockPermissions = {
    canOpenFiles: refs.permissions.canOpenFiles,
    canWrite: refs.permissions.canWrite,
    isAdmin: isRepoAdmin,
    username: session?.user.username ?? "",
  };

  const openFile = (lock: FileLock) => void navigate(blobPath(repo, lock.branch, lock.path));

  const unlock = async (chosen: FileLock[]) => {
    const others = chosen.filter((lock) => lock.owner !== permissions.username);
    if (others.length > 0 && !await confirm({
      title: "Unlock files",
      message: `Release locks held by others? ${others.map((lock) => `${lock.path} (${lock.owner})`).join(", ")}`,
      confirmLabel: "Unlock",
      danger: true,
    })) return;
    for (const lock of chosen) {
      await refs.send(`locks?path=${encodeURIComponent(lock.path)}`, undefined, "DELETE");
    }
    notify(chosen.length === 1 ? `Unlocked ${chosen[0].path}.` : `Unlocked ${chosen.length} files.`);
  };

  async function acquire(event: FormEvent) {
    event.preventDefault();
    if (busy || !path.trim()) return;
    setBusy(true);
    setError("");
    try {
      await refs.send("locks", { path: path.trim().replace(/^\/+/, ""), reason: reason.trim() });
      setPath("");
      setReason("");
    } catch (failure) {
      setError(failure instanceof Error ? failure.message : String(failure));
    } finally {
      setBusy(false);
    }
  }

  const list = useRowMenu({
    rows,
    idOf: (lock) => lock.path,
    nameOf: (lock) => lock.path,
    plural: "locks",
    build: (picked) => lockMenu(picked, permissions, { openFile, copy: refs.copy, unlock }),
    onOpen: permissions.canOpenFiles ? openFile : undefined,
  });
  const header = { sort, onToggle: toggle };

  return (
    <section className="section-panel">
      <div className="section-panel-head">
        <h2 className="section-panel-title refs-title">Active binary CAD locks ({locks.length})</h2>
      </div>
      {error && <p className="form-error refs-note" role="alert">{error}</p>}
      {locks.length === 0 ? <p className="muted refs-note">No files are locked.</p> : (
        <div className="table-scroll">
          <table className="data-table refs-table" role="grid" aria-multiselectable="true" aria-label="Locks">
            <thead>
              <tr>
                <SortHeader column="path" label="Path" {...header} />
                <SortHeader column="owner" label="Owner" className="col-fit" {...header} />
                <SortHeader column="branch" label="Branch" className="col-fit refs-extra" {...header} />
                <SortHeader column="reason" label="Reason" className="refs-extra" {...header} />
                <th className="col-menu" aria-label="Actions" />
              </tr>
            </thead>
            <tbody>
              {rows.map((lock) => (
                <tr key={lock.path} {...list.rowProps(lock.path)}>
                  <td className="mono refs-name">{lock.path}</td>
                  <td className="col-fit">{lock.owner}</td>
                  <td className="col-fit mono refs-extra">{lock.branch}</td>
                  <td className="refs-clip refs-extra" title={lock.reason}>{lock.reason || "—"}</td>
                  <td className="col-menu">{list.button(lock.path, `Actions for lock ${lock.path}`)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}
      {refs.permissions.canWrite && (
        <form className="account-form refs-form" onSubmit={(event) => void acquire(event)}>
          <label>
            File path to lock
            <input value={path} placeholder="cad/rear_wing.step" disabled={busy} required onChange={(event) => setPath(event.target.value)} />
          </label>
          <label>
            Reason
            <input value={reason} placeholder="Optional" disabled={busy} onChange={(event) => setReason(event.target.value)} />
          </label>
          <button type="submit" className="btn" disabled={busy || !path.trim()}>Lock file</button>
        </form>
      )}
    </section>
  );
}
