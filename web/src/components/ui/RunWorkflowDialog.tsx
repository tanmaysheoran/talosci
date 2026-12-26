import React, { useEffect, useMemo, useState, type FormEvent } from "react";
import { useNavigate } from "react-router";
import { runPath } from "../../app/paths";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { Dialog } from "./Dialog";
import { RefPicker } from "./RefPicker";

export const RunWorkflowDialog: React.FC<{
  open: boolean;
  onClose: () => void;
  defaultRef?: string;
  initialProfile?: string;
}> = ({ open, onClose, defaultRef, initialProfile }) => {
  const { client, mode } = useSession();
  const { repo, status, snapshots, branches, defaultBranch, refresh } = useRepo();
  const navigate = useNavigate();

  const configured = status?.pipeline?.profiles;
  const profiles = useMemo(() => {
    const names = configured?.length ? configured : ["fast"];
    return initialProfile && !names.includes(initialProfile) ? [...names, initialProfile] : names;
  }, [configured, initialProfile]);
  const defaultProfile = profiles.includes("fast") ? "fast" : profiles[0];
  const [profile, setProfile] = useState(defaultProfile);
  const [rev, setRev] = useState(defaultRef || defaultBranch);
  const [commitOutputs, setCommitOutputs] = useState(false);
  const [commitMessage, setCommitMessage] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (open) {
      setProfile((prev) => initialProfile ?? (profiles.includes(prev) ? prev : defaultProfile));
      setCommitOutputs(false);
      setCommitMessage("");
      setRev(defaultRef || defaultBranch);
      setError("");
    }
  }, [open, defaultRef, defaultBranch, profiles, defaultProfile, initialProfile]);

  const isBranch = branches.some((b) => b.name === rev) || rev === "HEAD";
  const canCommit = isBranch && Boolean(status?.status.head_snapshot);

  async function handleSubmit(event: FormEvent) {
    event.preventDefault();
    if (!client.startRun || busy) return;
    setBusy(true);
    setError("");
    try {
      const effectiveRev = mode === "local" && !commitOutputs && rev === defaultBranch ? undefined : rev;
      const run = await client.startRun(repo, profile, {
        rev: effectiveRev,
        commitMessage: commitOutputs && canCommit
          ? (commitMessage.trim() || `Run ${profile} pipeline`)
          : undefined,
      });
      refresh();
      onClose();
      void navigate(runPath(repo, run.id));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <Dialog
      open={open}
      title="Run pipeline workflow"
      description="Select a profile from talos.yaml and the target branch or snapshot."
      onClose={onClose}
    >
      <form className="account-form" onSubmit={(event) => void handleSubmit(event)}>
        <label className="form-field">
          <span>Profile</span>
          <select
            className="ref-select form-select"
            value={profile}
            onChange={(event) => setProfile(event.target.value)}
            disabled={busy}
          >
            {profiles.map((p) => (
              <option key={p} value={p}>{p}</option>
            ))}
          </select>
        </label>

        <div className="form-field">
          <span>Target revision</span>
          <RefPicker
            ariaLabel="Run target revision"
            variant="field"
            value={rev}
            branches={branches}
            snapshots={snapshots?.snapshots ?? []}
            disabled={busy}
            onChange={setRev}
          />
        </div>

        <label className="form-checkbox">
          <input
            type="checkbox"
            checked={commitOutputs && canCommit}
            disabled={busy || !canCommit}
            onChange={(event) => setCommitOutputs(event.target.checked)}
          />
          <span>Commit run outputs back to branch</span>
        </label>

        {commitOutputs && canCommit && (
          <label className="form-field">
            <span>Commit message</span>
            <input
              type="text"
              value={commitMessage}
              placeholder={`Run ${profile} pipeline`}
              onChange={(event) => setCommitMessage(event.target.value)}
              disabled={busy}
              maxLength={4096}
            />
          </label>
        )}

        {error && <p className="form-error" role="alert">{error}</p>}

        <div className="modal-actions">
          <button type="button" className="btn" onClick={onClose} disabled={busy}>
            Cancel
          </button>
          <button type="submit" className="btn btn-primary" disabled={busy || !status?.pipeline}>
            {busy ? "Starting…" : `Run ${profile}`}
          </button>
        </div>
      </form>
    </Dialog>
  );
};
