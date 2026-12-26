import { useState, type FormEvent } from "react";
import { useNavigate } from "react-router";
import { pullDetailPath } from "../../app/paths";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { Dialog } from "../../components/ui/Dialog";
import type { PullSummary } from "../../core/actions/pullActions";

export function NewPullDialog({ open, source, target, onClose }: {
  open: boolean;
  source: string;
  target: string;
  onClose: () => void;
}) {
  const { client } = useSession();
  const { repo, branches, branchNames, defaultBranch, refresh } = useRepo();
  const navigate = useNavigate();
  const key = JSON.stringify([source, target]);
  const [picked, setPicked] = useState<{ key: string; source?: string; target?: string }>({ key });
  const [title, setTitle] = useState("");
  const [description, setDescription] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const chosen = picked.key === key ? picked : { key };
  const known = (name?: string) => (name && branchNames.includes(name) ? name : undefined);
  const targetBranch = known(chosen.target) ?? known(target)
    ?? known(defaultBranch !== source ? defaultBranch : "")
    ?? branchNames.find((name) => name !== source) ?? "";
  const sourceBranch = chosen.source
    ?? known(source) ?? branchNames.find((name) => name !== targetBranch) ?? "";

  async function handleCreate(event: FormEvent) {
    event.preventDefault();
    if (!client.mutate || busy) return;
    setBusy(true);
    setError("");
    try {
      const created = await client.mutate<PullSummary>(repo, "pulls", {
        title: title.trim(),
        description: description.trim(),
        source_branch: sourceBranch,
        target_branch: targetBranch,
      });
      setTitle("");
      setDescription("");
      refresh();
      void navigate(pullDetailPath(repo, created.number));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }

  const close = () => {
    setError("");
    onClose();
  };

  return (
    <Dialog open={open} title="New pull request" onClose={close}>
      <form className="account-form" onSubmit={(e) => void handleCreate(e)}>
        <div className="upload-stl-options">
          <label className="form-field">
            <span>Source branch (head)</span>
            <select
              className="ref-select form-select"
              value={sourceBranch}
              disabled={busy}
              onChange={(e) => setPicked({ ...chosen, source: e.target.value })}
              required
            >
              <option value="">Select branch…</option>
              {branches.map((b) => (
                <option key={b.name} value={b.name}>{b.name}</option>
              ))}
            </select>
          </label>
          <label className="form-field">
            <span>Target branch (base)</span>
            <select
              className="ref-select form-select"
              value={targetBranch}
              disabled={busy}
              onChange={(e) => setPicked({ ...chosen, target: e.target.value })}
              required
            >
              {branches.map((b) => (
                <option key={b.name} value={b.name}>{b.name}</option>
              ))}
            </select>
          </label>
        </div>
        <label className="form-field">
          <span>Title</span>
          <input
            type="text"
            value={title}
            placeholder="Increase bracket thickness to 4 mm"
            disabled={busy}
            onChange={(e) => setTitle(e.target.value)}
            required
          />
        </label>
        <label className="form-field">
          <span>Engineering notes (optional)</span>
          <textarea
            rows={4}
            value={description}
            disabled={busy}
            onChange={(e) => setDescription(e.target.value)}
          />
        </label>
        {error && <p className="form-error" role="alert">{error}</p>}
        <div className="modal-actions">
          <button type="button" className="btn" disabled={busy} onClick={close}>
            Cancel
          </button>
          <button type="submit" className="btn btn-primary" disabled={busy || !sourceBranch || !title.trim()}>
            {busy ? "Opening…" : "Open pull request"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
