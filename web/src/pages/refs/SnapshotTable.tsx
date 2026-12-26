import { Link } from "react-router";
import { treePath } from "../../app/paths";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { GateSummaryStatus } from "../../components/diff/GateStatus";
import { SortHeader } from "../../components/ui/SortHeader";
import { TimeViewPicker, Timestamp } from "../../components/ui/Timestamp";
import { commitMenu } from "../../core/actions/commitActions";
import { parseAuthor } from "../../core/author";
import { sortRows, useSort } from "../../core/sorting";
import type { GateSummary, SnapshotLogEntry } from "../../types";
import { useRefCommands } from "./useRefCommands";
import { useRowMenu } from "./useRowMenu";

const HISTORY_ORDER = { column: "history", direction: "asc" } as const;

function gateRank({ failed, warned, passed }: GateSummary): number {
  return failed ? 3 : warned ? 2 : passed ? 1 : 0;
}

export function SnapshotTable({ entries, title, storageKey, file }: {
  entries: SnapshotLogEntry[];
  title: string;
  storageKey: string;
  file?: string;
}) {
  const { repo } = useRepo();
  const { client } = useSession();
  const refs = useRefCommands();
  const { sort, toggle } = useSort(storageKey, HISTORY_ORDER);
  const rows = sortRows(entries, sort, {
    actor: (entry) => `${entry.actor_type} ${parseAuthor(entry.author).name}`,
    gates: (entry) => gateRank(entry.gate_summary),
    derivations: (entry) => entry.derivation_count,
  });

  const download = (entry: SnapshotLogEntry) => {
    if (!file || !client.fileUrl || !entry.matched_paths?.includes(file)) return undefined;
    const href = client.fileUrl(repo, entry.id, file);
    return () => {
      const link = document.createElement("a");
      link.href = href;
      link.download = "";
      link.click();
    };
  };

  const list = useRowMenu({
    rows,
    idOf: ({ id }) => id,
    nameOf: ({ id }) => id.slice(0, 10),
    plural: "snapshots",
    build: (picked) => {
      const chosen = new Set(picked.map(({ id }) => id));
      return commitMenu(entries.filter(({ id }) => chosen.has(id)), refs.permissions, { ...refs, download });
    },
    onOpen: refs.permissions.canOpenFiles ? ({ id }) => refs.openFiles(id) : undefined,
  });
  const header = { sort, onToggle: toggle };

  return (
    <section className="section-panel">
      <div className="section-panel-head">
        <h2 className="section-panel-title refs-title">{title} ({entries.length})</h2>
        <div className="refs-head-tools">
          {sort.column !== "history" && (
            <button type="button" className="btn btn-sm" onClick={() => toggle("history")}>History order</button>
          )}
          <TimeViewPicker />
        </div>
      </div>
      <div className="table-scroll">
        <table className="data-table refs-table" role="grid" aria-multiselectable="true" aria-label={title}>
          <thead>
            <tr>
              <th className="col-fit">Snapshot</th>
              <th>Message</th>
              <SortHeader column="actor" label="Actor" className="col-fit refs-extra" {...header} />
              <SortHeader column="gates" label="Gates" className="col-fit refs-extra" {...header} />
              <SortHeader column="derivations" label="Derivations" className="right col-fit refs-extra" {...header} />
              <th className="col-fit refs-extra">Timestamp</th>
              <th className="col-menu" aria-label="Actions" />
            </tr>
          </thead>
          <tbody>
            {rows.map((entry) => {
              const author = parseAuthor(entry.author);
              return (
                <tr key={entry.id} {...list.rowProps(entry.id)}>
                  <td className="col-fit mono">
                    {refs.permissions.canOpenFiles
                      ? <Link to={treePath(repo, entry.id)} className="table-link">{entry.id.slice(0, 10)}</Link>
                      : entry.id.slice(0, 10)}
                    {entry.tags.length > 0 && <span className="pill refs-pill">{entry.tags.join(", ")}</span>}
                  </td>
                  <td className="sans-cell refs-message" role="cell">
                    {entry.message}
                    {entry.rewrites?.map((rewrite) => (
                      <span key={rewrite.original} className="pill refs-pill">
                        {rewrite.operation} from {rewrite.original.slice(0, 10)}
                        {rewrite.validation_required && " · validation required"}
                      </span>
                    ))}
                  </td>
                  <td className="col-fit refs-extra">
                    <span className={`pill ${entry.actor_type === "agent" ? "pill-accent" : ""}`}>{entry.actor_type}</span>{" "}
                    <span className="muted" title={author.email ?? undefined}>{author.name}</span>
                  </td>
                  <td className="col-fit refs-extra"><GateSummaryStatus summary={entry.gate_summary} /></td>
                  <td className="right col-fit refs-extra">{entry.derivation_count}</td>
                  <td className="col-fit muted refs-extra"><Timestamp value={entry.timestamp} /></td>
                  <td className="col-menu">{list.button(entry.id, `Actions for snapshot ${entry.id.slice(0, 10)}`)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}
