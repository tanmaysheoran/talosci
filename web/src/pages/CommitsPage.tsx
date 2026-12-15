import React from "react";
import { Link, useNavigate, useParams } from "react-router";
import { commitsPath, comparePath, treePath } from "../app/paths";
import { useRepo } from "../app/RepoContext";
import { GateSummaryStatus } from "../components/diff/GateStatus";
import { RefPicker } from "../components/ui/RefPicker";
import { EmptyState, LoadingState } from "../components/ui/StatusMessage";
import { parseAuthor } from "../core/author";

export const CommitsPage: React.FC = () => {
  const { repo, snapshots, branches, defaultBranch, loading } = useRepo();
  const params = useParams();
  const navigate = useNavigate();

  const ref = params["*"] || defaultBranch || "HEAD";
  const entries = snapshots?.snapshots ?? [];

  return (
    <div className="page-container gh-page">
      <div className="code-toolbar">
        <div className="code-toolbar-left">
          <RefPicker
            ariaLabel="Commits reference"
            value={ref}
            branches={branches}
            snapshots={entries}
            onChange={(nextRef) => void navigate(commitsPath(repo, nextRef))}
          />
          <Link to={treePath(repo, ref)} className="btn btn-sm">
            Browse files
          </Link>
        </div>
      </div>

      {loading && !snapshots && <LoadingState message="Loading commit history…" />}

      {snapshots && entries.length === 0 && (
        <EmptyState
          title="No commits yet"
          description="Upload or create a file to record the first snapshot."
        />
      )}

      {entries.length > 0 && (
        <section className="section-panel">
          <div className="section-panel-head">
            <span className="section-panel-title">Commits ({entries.length})</span>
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
                  const stamp = entry.timestamp.length >= 16 && entry.timestamp[10] === "T"
                    ? entry.timestamp.slice(0, 16).replace("T", " ")
                    : entry.timestamp;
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
                      <td className="sans-cell">{entry.message}</td>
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
                      <td className="col-fit muted">{stamp}</td>
                      <td className="right col-fit">
                        <div className="inline-actions">
                          <Link to={treePath(repo, entry.id)} className="btn btn-sm">
                            Files
                          </Link>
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
