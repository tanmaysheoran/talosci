import React, { useCallback, useState } from "react";
import { useSession } from "../app/SessionContext";
import { useResource } from "../core/useResource";
import type { SnapshotsPayload } from "../types";
import { Link, useNavigate, useParams, useSearchParams } from "react-router";
import { commitsPath, treePath } from "../app/paths";
import { useRepo } from "../app/RepoContext";
import { RefPicker } from "../components/ui/RefPicker";
import { EmptyState, LoadingState } from "../components/ui/StatusMessage";
import { SnapshotTable } from "./refs/SnapshotTable";

export const CommitsPage: React.FC = () => {
  const { repo, snapshots, branches, defaultBranch, loading } = useRepo();
  const params = useParams();
  const navigate = useNavigate();

  const ref = params["*"] || defaultBranch || "HEAD";
  const { client, staticDemo } = useSession();
  const [searchParams, setSearchParams] = useSearchParams();
  const initialPath = searchParams.get("path") ?? "";
  const [search, setSearch] = useState("");
  const [path, setPath] = useState(initialPath);
  const [file, setFile] = useState(initialPath);
  const [since, setSince] = useState("");
  const load = useCallback(() => client.repoData!<SnapshotsPayload>(repo, "snapshots",
    { branch: ref, limit: "500", ...(file ? { path: file } : {}), ...(since ? { since } : {}) }),
    [client, repo, ref, file, since, snapshots]);
  const history = useResource(!staticDemo && client.repoData && snapshots?.snapshots.length ? load : null);
  const source = history.data ?? (file || since ? null : snapshots);
  const entries = (source?.snapshots ?? []).filter(entry =>
    [entry.id, entry.author, entry.message, ...entry.tags].some(value => value.toLowerCase().includes(search.trim().toLowerCase())));

  return (
    <div className="page-container gh-page">
      <div className="code-toolbar">
        <div className="code-toolbar-left">
          <RefPicker
            ariaLabel="Commits reference"
            value={ref}
            branches={branches}
            snapshots={snapshots?.snapshots ?? []}
            onChange={(nextRef) => void navigate(commitsPath(repo, nextRef))}
          />
          <Link to={treePath(repo, ref)} className="btn btn-sm">
            Browse files
          </Link>
        </div>
      </div>

      <form className="account-form commit-filters" onSubmit={e => {
        e.preventDefault();
        const next = path.trim();
        setFile(next);
        setSearchParams(next ? { path: next } : {});
      }}>
        <label>Search history<input type="search" placeholder="Message, author, tag or ID" value={search} onChange={e => setSearch(e.target.value)} /></label>
        {!staticDemo && client.repoData && <>
          <label>Since (UTC date)<input type="date" value={since} onChange={e => setSince(e.target.value)} /></label>
          <label>File path<input value={path} onChange={e => setPath(e.target.value)} placeholder="params/wing.yaml" /></label>
          <button className="btn">Filter by path</button>
          {file && <button type="button" className="btn" onClick={() => { setFile(""); setPath(""); setSearchParams({}); }}>Clear path</button>}
        </>}
      </form>
      {history.error && <p role="alert">{history.error}</p>}
      {loading && !snapshots && <LoadingState message="Loading commit history…" />}

      {snapshots && entries.length === 0 && (
        <EmptyState
          title={search || file || since ? "No matching snapshots" : "No commits yet"}
          description={search || file || since ? "Change the search, date or file path." : "Upload or create a file to record the first snapshot."}
        />
      )}

      {entries.length > 0 && <SnapshotTable entries={entries} title="Commits" storageKey="commits" file={file} />}
    </div>
  );
};
