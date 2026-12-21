import React, { useState, type FormEvent } from "react";
import { useNavigate } from "react-router";
import { comparePath } from "../app/paths";
import { useRepo } from "../app/RepoContext";
import { useSession } from "../app/SessionContext";
import { useTheme } from "../app/ThemeContext";
import { BranchActions } from "../viewers/review/BranchActions";
import { ReleaseHistory } from "./ReleaseHistory";
import { BranchesPage } from "./BranchesPage";

export const RepoBranchesPage: React.FC = () => {
  const { client, mode, staticDemo } = useSession();
  const { theme } = useTheme();
  const {
    repo,
    status,
    snapshots,
    branches,
    defaultBase,
    defaultHead,
    role,
    canWrite,
    isRepoAdmin,
    version,
    refresh,
    loading,
  } = useRepo();
  const navigate = useNavigate();

  const [lockPath, setLockPath] = useState("");
  const [lockReason, setLockReason] = useState("");
  const [lockBusy, setLockBusy] = useState(false);
  const [lockError, setLockError] = useState("");

  const locks = status?.status.locks ?? [];

  async function handleAcquireLock(event: FormEvent) {
    event.preventDefault();
    if (!client.mutate || lockBusy || !lockPath.trim()) return;
    setLockBusy(true);
    setLockError("");
    try {
      await client.mutate(repo, "locks", {
        path: lockPath.trim().replace(/^\/+/, ""),
        reason: lockReason.trim(),
      });
      setLockPath("");
      setLockReason("");
      refresh();
    } catch (err) {
      setLockError(err instanceof Error ? err.message : String(err));
    } finally {
      setLockBusy(false);
    }
  }

  async function handleUnlock(path: string) {
    if (!client.mutate || lockBusy) return;
    setLockBusy(true);
    setLockError("");
    try {
      await client.mutate(repo, `locks?path=${encodeURIComponent(path)}`, undefined, "DELETE");
      refresh();
    } catch (err) {
      setLockError(err instanceof Error ? err.message : String(err));
    } finally {
      setLockBusy(false);
    }
  }

  return (
    <div className="gh-page">
      {canWrite && !staticDemo && client.mutate && (
        <div className="page-container">
          <BranchActions
            client={client}
            repo={repo}
            theme={theme}
            branches={branches}
            comparison={{ base: defaultBase, head: defaultHead }}
            version={version}
            role={role}
            mode={mode}
            refreshMetadata={refresh}
          />
        </div>
      )}

      {!staticDemo && client.repoData && <div className="page-container"><ReleaseHistory /></div>}
      {!staticDemo && (
        <div className="page-container">
          <section className="section-panel pr-card-pad">
            <div className="section-panel-head">
              <span className="section-panel-title">
                Active binary CAD locks ({locks.length})
              </span>
            </div>
            {lockError && <p className="form-error" role="alert">{lockError}</p>}
            {locks.length === 0 ? (
              <p className="muted">No files are currently locked. Lock binary STEP/STL assets to prevent conflicting edits.</p>
            ) : (
              <div className="table-scroll">
                <table className="data-table mono">
                  <thead>
                    <tr>
                      <th>Path</th>
                      <th className="col-fit">Owner</th>
                      <th className="col-fit">Branch</th>
                      <th>Reason</th>
                      <th className="col-fit">Action</th>
                    </tr>
                  </thead>
                  <tbody>
                    {locks.map((lk) => (
                      <tr key={lk.path}>
                        <td>{lk.path}</td>
                        <td className="col-fit">{lk.owner}</td>
                        <td className="col-fit">{lk.branch}</td>
                        <td>{lk.reason || "—"}</td>
                        <td className="col-fit">
                          {canWrite && (
                            <button
                              type="button"
                              className="btn btn-sm"
                              disabled={lockBusy}
                              onClick={() => void handleUnlock(lk.path)}
                            >
                              {isRepoAdmin ? "Unlock" : "Release"}
                            </button>
                          )}
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            {canWrite && client.mutate && (
              <form className="account-row lock-create-form" onSubmit={(e) => void handleAcquireLock(e)}>
                <label>
                  File path to lock
                  <input
                    value={lockPath}
                    placeholder="cad/rear_wing.step"
                    disabled={lockBusy}
                    onChange={(e) => setLockPath(e.target.value)}
                    required
                  />
                </label>
                <label>
                  Reason
                  <input
                    value={lockReason}
                    placeholder="Editing endplate geometry"
                    disabled={lockBusy}
                    onChange={(e) => setLockReason(e.target.value)}
                  />
                </label>
                <button type="submit" className="btn btn-primary" disabled={lockBusy || !lockPath.trim()}>
                  Lock file
                </button>
              </form>
            )}
          </section>
        </div>
      )}

      <BranchesPage
        data={snapshots}
        loading={loading}
        baseRef={defaultBase}
        headRef={defaultHead}
        onSelectCompare={
          staticDemo
            ? undefined
            : (base, head) => void navigate(comparePath(repo, base, head))
        }
      />
    </div>
  );
};
