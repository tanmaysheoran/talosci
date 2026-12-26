import { Icon } from "../../components/ui/Icon";
import { EmptyState } from "../../components/ui/StatusMessage";

export function EmptyFolder({ unborn, writable, pushUrl, onUpload, onCreate }: {
  unborn: boolean;
  writable: boolean;
  pushUrl?: string;
  onUpload: () => void;
  onCreate: () => void;
}) {
  return (
    <div className="empty-repo-stack">
      <EmptyState
        title={unborn ? "This repository is empty" : "Empty directory"}
        description={unborn && writable ? "Add a file to create your first snapshot." : "No files found at this path."}
        action={writable ? (
          <div className="inline-actions">
            <button type="button" className="btn btn-primary" onClick={onUpload}>
              <Icon name="upload" size={14} />
              <span>Upload files</span>
            </button>
            <button type="button" className="btn" onClick={onCreate}>
              <Icon name="plus" size={14} />
              <span>Create a file</span>
            </button>
          </div>
        ) : undefined}
      />
      {unborn && pushUrl && (
        <div className="empty-repo-push">
          <h3>Push an existing repository</h3>
          <pre className="clone-code mono">{`talos remote add origin ${pushUrl}\ntalos push`}</pre>
        </div>
      )}
    </div>
  );
}
