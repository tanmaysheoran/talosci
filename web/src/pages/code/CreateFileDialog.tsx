import { useEffect, useState, type FormEvent } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { ShareOffset } from "../../components/ui/Timestamp";
import { cleanPath } from "../../core/actions/fileChanges";
import type { ApiClient } from "../../core/api";

export function CreateFileDialog({ initialPath, repo, branch, parent, existingPaths, client, onClose, onCreated }: {
  initialPath: string | null;
  repo: string;
  branch: string | undefined;
  parent: string | null;
  existingPaths: ReadonlySet<string>;
  client: ApiClient;
  onClose: () => void;
  onCreated: (path: string, snapshot: string) => void;
}) {
  const open = initialPath !== null;
  const [path, setPath] = useState("");
  const [contents, setContents] = useState("");
  const [message, setMessage] = useState("");
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState("");

  useEffect(() => {
    if (initialPath === null) return;
    setPath(initialPath);
    setContents("");
    setMessage("");
    setError("");
  }, [initialPath]);

  const close = () => {
    if (!saving) onClose();
  };

  async function create(event: FormEvent) {
    event.preventDefault();
    if (saving || !client.mutate) return;
    if (!path.trim() || !message.trim()) {
      setError("Enter both a file path and a commit message.");
      return;
    }
    setSaving(true);
    setError("");
    try {
      const file = cleanPath(path);
      if (existingPaths.has(file)) throw new Error("That path already exists. Open the file to edit it.");
      const result = await client.mutate<{ snapshot_id: string }>(repo, "commits", {
        branch,
        parent,
        changes: [{ path: file, text: contents }],
        message: message.trim(),
      });
      onClose();
      onCreated(file, result.snapshot_id);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setSaving(false);
    }
  }

  return (
    <Dialog
      open={open}
      title="Create new file"
      description={`Commit directly to ${branch ?? "current branch"}.`}
      onClose={close}
      wide
    >
      <form className="account-form" onSubmit={(event) => void create(event)}>
        <label className="form-field">
          <span>File path</span>
          <input
            type="text"
            className="mono"
            value={path}
            onChange={(event) => setPath(event.target.value)}
            placeholder="README.md"
            required
            disabled={saving}
            autoFocus
          />
        </label>
        <label className="form-field">
          <span>Contents</span>
          <textarea
            className="form-textarea mono"
            rows={10}
            value={contents}
            onChange={(event) => setContents(event.target.value)}
            disabled={saving}
          />
        </label>
        <label className="form-field">
          <span>Commit message</span>
          <input
            type="text"
            value={message}
            onChange={(event) => setMessage(event.target.value)}
            placeholder="Add file"
            required
            maxLength={4096}
            disabled={saving}
          />
        </label>
        <ShareOffset disabled={saving} />
        {error && <p className="form-error" role="alert">{error}</p>}
        <div className="modal-actions">
          <button type="button" className="btn" onClick={close} disabled={saving}>Cancel</button>
          <button type="submit" className="btn btn-primary" disabled={saving}>
            {saving ? "Committing…" : "Commit file"}
          </button>
        </div>
      </form>
    </Dialog>
  );
}
