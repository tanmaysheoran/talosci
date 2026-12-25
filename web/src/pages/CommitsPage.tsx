import React, { useCallback, useState } from "react";
import { useSession } from "../app/SessionContext";
import { useResource } from "../core/useResource";
import type { SnapshotsPayload } from "../types";
import { Link, useNavigate, useParams, useSearchParams } from "react-router";
import { commitsPath, comparePath, treePath } from "../app/paths";
import { useRepo } from "../app/RepoContext";
import { GateSummaryStatus } from "../components/diff/GateStatus";
import { RefPicker } from "../components/ui/RefPicker";
import { EmptyState, LoadingState } from "../components/ui/StatusMessage";
import { TimeViewPicker, Timestamp } from "../components/ui/Timestamp";
import { parseAuthor } from "../core/author";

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

      <form className="account-row" onSubmit={e => {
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

      {entries.length > 0 && (
        <section className="section-panel">
          <div className="section-panel-head">
            <span className="section-panel-title">Commits ({entries.length})</span>
            <TimeViewPicker />
          </div>
          <div className="table-scroll">
            <table className="data-table mono">
              <thead>
                <tr>
                  <th className="col-fit">Snapshot</th>
                  <th>Message</th>
                  <th className="col-fit">Actor</th>
                  <th className="col-fit">Gates</th>
                  <th className="right col-fit">Derivations</th>
                  <th className="col-fit">Timestamp</th>
                  <th className="right col-fit">Actions</th>
                </tr>
              </thead>
              <tbody>
                {entries.map((entry) => {
                  const parent = entry.parents[0];
                  return (
                    <tr key={entry.id}>
                      <td className="col-fit">
                        <Link to={treePath(repo, entry.id)} className="table-link">
                          {entry.id.slice(0, 10)}
                        </Link>
                        {entry.tags.length > 0 && (
                          <span className="pill">{entry.tags.join(", ")}</span>
                        )}
                      </td>
                      <td className="sans-cell">{entry.message}
                        {entry.rewrites?.map(r => <span key={r.original} className="pill">
                          {r.operation} from {r.original.slice(0,10)}{r.validation_required && " · validation required"}
                        </span>)}
                      </td>
                      <td className="col-fit">
                        {(() => {
                          const author = parseAuthor(entry.author);
                          return (
                            <>
                              <span className={`pill ${entry.actor_type === "agent" ? "pill-accent" : ""}`}>
                                {entry.actor_type}
                              </span>{" "}
                              <span className="muted" title={author.email ?? undefined}>
                                {author.name}
                              </span>
                            </>
                          );
                        })()}
                      </td>
                      <td className="col-fit">
                        <GateSummaryStatus summary={entry.gate_summary} />
                      </td>
                      <td className="right col-fit">{entry.derivation_count}</td>
                      <td className="col-fit muted"><Timestamp value={entry.timestamp} /></td>
                      <td className="right col-fit">
                        <div className="inline-actions">
                          <Link to={treePath(repo, entry.id)} className="btn btn-sm">
                            Files
                          </Link>
                          {file && entry.matched_paths?.includes(file) && client.fileUrl && <a className="btn btn-sm" download href={client.fileUrl(repo,entry.id,file)}>Download</a>}
                          {parent && (
                            <Link to={comparePath(repo, parent, entry.id)} className="btn btn-sm">
                              Diff
                            </Link>
                          )}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </section>
      )}
    </div>
  );
};
