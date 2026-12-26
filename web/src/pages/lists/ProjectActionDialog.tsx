import { useState } from "react";
import { useSession } from "../../app/SessionContext";
import { Dialog } from "../../components/ui/Dialog";
import type { Project, ProjectAction } from "../../core/api";

export function ProjectActionDialog({ project, kind, onClose }: {
  project: Project;
  kind: ProjectAction["action"];
  onClose: () => void;
}) {
  const { client, refreshProjects } = useSession();
  const [typedName, setTypedName] = useState("");
  const [actionBusy, setActionBusy] = useState(false);
  const [actionError, setActionError] = useState("");
  const blocked = kind === "delete" && (!project.delete_token || typedName !== project.name);
  const label = kind === "remove" ? "Remove from Workbench" : "Delete project and files";

  const closeAction = () => {
    if (!actionBusy) onClose();
  };

  const confirmAction = async () => {
    if (actionBusy || !client.projectAction || blocked) return;
    const action: ProjectAction = kind === "remove"
      ? { action: "remove" }
      : { action: "delete", confirm_name: typedName, delete_token: project.delete_token! };
    setActionBusy(true);
    setActionError("");
    try {
      const result = await client.projectAction(project.id, action);
      if (result.id !== project.id || result.action !== kind) {
        throw new Error("The server did not confirm this project action.");
      }
      onClose();
      refreshProjects();
    } catch (error) {
      setActionError(error instanceof Error ? error.message : String(error));
    } finally {
      setActionBusy(false);
    }
  };

  return (
    <Dialog
      open
      title={kind === "remove" ? "Remove project from Workbench" : "Delete project and files"}
      onClose={closeAction}
      footer={(
        <>
          <button type="button" className="btn" disabled={actionBusy} onClick={closeAction}>Cancel</button>
          <button
            type="button"
            className={`btn ${kind === "delete" ? "btn-danger" : "btn-primary"}`}
            disabled={actionBusy || blocked}
            onClick={() => void confirmAction()}
          >
            {actionBusy ? "Working…" : label}
          </button>
        </>
      )}
    >
      {kind === "remove" ? (
        <p>
          Remove {project.name} from this Workbench? Your files and Talos history stay on disk. You can also remove an entry if the folder no longer exists.
        </p>
      ) : (
        <div className="project-delete-warning">
          <p><strong>This permanently deletes the local folder, including untracked files, and all Talos history. This cannot be undone.</strong></p>
          <label className="form-field">
            Local folder
            <code className="project-action-path">{project.path ?? "Folder path unavailable"}</code>
          </label>
          <label className="form-field">
            <span className="project-delete-prompt">Type <strong>{project.name}</strong> to confirm</span>
            <input
              autoFocus
              aria-label="Type project name to confirm"
              value={typedName}
              onChange={(event) => setTypedName(event.target.value)}
              disabled={actionBusy}
            />
          </label>
        </div>
      )}
      {project.path && kind === "remove" && (
        <p className="project-action-path-label">Local folder: <code className="project-action-path">{project.path}</code></p>
      )}
      {actionError && <p className="form-error" role="alert">{actionError}</p>}
    </Dialog>
  );
}
