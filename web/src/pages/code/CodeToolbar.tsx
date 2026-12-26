import type { KeyboardEvent, RefObject } from "react";
import { Link } from "react-router";
import { commitsPath } from "../../app/paths";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { Icon } from "../../components/ui/Icon";
import { RefPicker } from "../../components/ui/RefPicker";
import { AddFileMenu } from "./AddFileMenu";
import { ClonePopover } from "./ClonePopover";
import type { Uploads } from "./useUploads";

export function CodeToolbar({
  rev, folder, writable, query, filterInput, uploads, onQuery, onFilterKey, onRev, onCreateFile,
}: {
  rev: string;
  folder: string;
  writable: boolean;
  query: string;
  filterInput: RefObject<HTMLInputElement | null>;
  uploads: Uploads;
  onQuery: (query: string) => void;
  onFilterKey: (event: KeyboardEvent<HTMLInputElement>) => void;
  onRev: (rev: string) => void;
  onCreateFile: () => void;
}) {
  const { mode, staticDemo } = useSession();
  const { repo, branches, snapshots, canWrite } = useRepo();
  const count = snapshots?.snapshots.length ?? 0;
  return (
    <div className="code-toolbar">
      <div className="code-toolbar-left">
        <RefPicker
          ariaLabel="Browse branch or snapshot"
          value={rev}
          branches={branches}
          snapshots={snapshots?.snapshots ?? []}
          onChange={onRev}
        />
        <Link to={commitsPath(repo, rev)} className="btn btn-sm">
          <Icon name="commit" size={14} />
          <span>Commits</span>
          {count > 0 && <span className="count-badge">{count}</span>}
        </Link>
        <input
          ref={filterInput}
          type="search"
          className="gh-filter-input file-filter"
          placeholder="Filter files"
          aria-label="Filter files"
          aria-keyshortcuts="/"
          title="Filter files (/)"
          value={query}
          onChange={(event) => onQuery(event.target.value)}
          onKeyDown={onFilterKey}
        />
      </div>
      <div className="code-toolbar-right">
        {mode === "server" && !staticDemo && <ClonePopover repo={repo} canWrite={canWrite} />}
        {writable && (
          <AddFileMenu
            onCreateFile={onCreateFile}
            onUploadFiles={uploads.pickFiles}
            onUploadFolder={uploads.pickFolder}
            onOpenUploadDialog={() => uploads.openDialog(folder)}
          />
        )}
      </div>
    </div>
  );
}
