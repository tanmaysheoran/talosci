import { Link } from "react-router";
import { runPath } from "../../app/paths";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { useConfirm } from "../../components/ui/Dialog";
import { MenuButton, useMenu, type OpenMenu } from "../../components/ui/Menu";
import { useNotice } from "../../components/ui/Notice";
import { SortHeader } from "../../components/ui/SortHeader";
import { Timestamp } from "../../components/ui/Timestamp";
import { runActions } from "../../core/actions/runActions";
import type { RunRecord } from "../../core/api";
import { toTsv, useCopy } from "../../core/copy";
import { sortRows, useSort } from "../../core/sorting";
import { useListSelection } from "../../core/useListSelection";
import { RUN_SORT, runColumns, runRef, runTitle } from "./columns";
import { formatDuration } from "./format";
import { useLinks } from "./useLinks";

function runTable(runs: RunRecord[]): string {
  return toTsv(
    ["State", "Run", "Run ID", "Profile", "Ref", "Actor", "Started", "Duration (s)", "ATR (AU)"],
    runs.map((run) => [
      run.state,
      runTitle(run),
      run.id,
      run.profile,
      runRef(run),
      run.actor,
      run.started_at ?? "",
      String(run.duration_seconds ?? ""),
      String(run.atr_units ?? ""),
    ]),
  );
}

export function RunTable({ runs, onRunAgain, onChanged }: {
  runs: RunRecord[];
  onRunAgain: (run: RunRecord) => void;
  onChanged: () => void;
}) {
  const { client, session } = useSession();
  const { repo, status, canWrite, isRepoAdmin } = useRepo();
  const { sort, toggle } = useSort("runs", RUN_SORT);
  const rows = sortRows(runs, sort, runColumns);
  const menu = useMenu();
  const copy = useCopy();
  const notify = useNotice();
  const confirm = useConfirm();
  const links = useLinks();
  const selection = useListSelection(rows.map((run) => run.id), {
    onOpen: (id) => links.go(runPath(repo, id)),
    onMenu: (id, element) => menu.openFrom(element, rowMenu(id)),
  });
  const { getRunLog, cancelRun, startRun } = client;

  async function cancel(list: RunRecord[]) {
    const one = list.length === 1;
    const accepted = await confirm({
      title: one ? "Cancel run" : `Cancel ${list.length} runs`,
      message: `Stop ${list.map((run) => `${runTitle(run)} (${run.id.slice(0, 8)})`).join(", ")}? Work in progress is lost.`,
      confirmLabel: one ? "Cancel run" : `Cancel ${list.length} runs`,
      cancelLabel: "Keep running",
      danger: true,
    });
    if (!accepted) return;
    try {
      for (const run of list) await client.cancelRun!(repo, run.id);
      notify(one ? "Cancellation requested." : `Cancellation requested for ${list.length} runs.`);
    } finally {
      onChanged();
    }
  }

  function rowMenu(id: string): OpenMenu {
    const ids = selection.selectForMenu(id);
    const chosen = rows.filter((run) => ids.includes(run.id));
    return {
      label: chosen.length === 1 ? runTitle(chosen[0]) : `${chosen.length} runs`,
      items: runActions(chosen, {
        ...links,
        repo,
        canWrite,
        isRepoAdmin,
        username: session?.user.username,
        hasPipeline: Boolean(status?.pipeline),
        copy,
        copyTable: (list) => copy(runTable(list), `${list.length} rows`),
        copyLog: getRunLog && (async (run) => copy(await getRunLog(repo, run.id), "log")),
        runAgain: startRun && onRunAgain,
        cancel: cancelRun && cancel,
      }),
    };
  }

  const header = (column: string, label: string, className: string) => (
    <SortHeader column={column} label={label} sort={sort} onToggle={toggle} className={className} />
  );

  return (
    <div className="table-scroll">
      <table className="data-table list-table mono" role="grid" aria-multiselectable="true" aria-label="Workflow runs">
        <thead>
          <tr>
            {header("state", "State", "col-fit")}
            {header("run", "Run", "cell-fill")}
            {header("profile", "Profile", "col-fit col-wide")}
            {header("ref", "Ref", "col-fit col-wide")}
            {header("actor", "Actor", "col-fit col-wide")}
            {header("started", "Started", "col-fit col-mid")}
            {header("duration", "Duration", "right col-fit col-wide")}
            {header("atr", "ATR (AU)", "right col-fit col-wide")}
            <th className="col-menu" aria-label="Actions" />
          </tr>
        </thead>
        <tbody>
          {rows.map((run) => (
            <tr key={run.id} {...selection.rowProps(run.id)} onContextMenu={menu.contextMenuHandler(() => rowMenu(run.id))}>
              <td className="col-fit">
                <span className={`pill run-state-pill state-${run.state}`}>{run.state}</span>
              </td>
              <td className="sans-cell cell-fill" title={runTitle(run)}>
                <Link to={runPath(repo, run.id)} className="table-link">{runTitle(run)}</Link>
                <span className="muted mono run-id-sub cell-note">{run.id.slice(0, 8)}</span>
              </td>
              <td className="col-fit col-wide">{run.profile}</td>
              <td className="col-fit col-wide">{runRef(run)}</td>
              <td className="col-fit col-wide">{run.actor}</td>
              <td className="col-fit col-mid">{run.started_at ? <Timestamp value={run.started_at} /> : "—"}</td>
              <td className="right col-fit col-wide">{formatDuration(run.duration_seconds)}</td>
              <td className="right col-fit col-wide">
                {typeof run.atr_units === "number" ? run.atr_units.toFixed(4) : "—"}
              </td>
              <td className="col-menu">
                <MenuButton label={`Actions for run ${run.id.slice(0, 8)}`} build={() => rowMenu(run.id)} />
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
