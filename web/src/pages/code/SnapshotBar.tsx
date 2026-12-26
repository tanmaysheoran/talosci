import { Link } from "react-router";
import { commitsPath } from "../../app/paths";
import { GateSummaryStatus } from "../../components/diff/GateStatus";
import { Timestamp } from "../../components/ui/Timestamp";
import { parseAuthor } from "../../core/author";
import type { SnapshotLogEntry } from "../../types";

export function SnapshotBar({ repo, rev, branch, snapshot }: {
  repo: string;
  rev: string;
  branch: string | undefined;
  snapshot: SnapshotLogEntry | null;
}) {
  if (!snapshot) {
    return (
      <div className="snapshot-bar">
        <div className="snapshot-bar-main">
          <span className="muted">No commits on {branch ?? "this branch"} yet</span>
        </div>
      </div>
    );
  }
  const author = parseAuthor(snapshot.author);
  return (
    <div className="snapshot-bar">
      <div className="snapshot-bar-main">
        <strong className="snapshot-author" title={author.email ?? undefined}>{author.name}</strong>
        <span className="snapshot-msg" title={snapshot.message}>{snapshot.message}</span>
      </div>
      <div className="snapshot-bar-meta">
        <GateSummaryStatus summary={snapshot.gate_summary} />
        <Link to={commitsPath(repo, rev)} className="mono snapshot-sha" title={snapshot.id}>
          {snapshot.id.slice(0, 8)}
        </Link>
        <span className="snapshot-time"><Timestamp value={snapshot.timestamp} /></span>
      </div>
    </div>
  );
}
