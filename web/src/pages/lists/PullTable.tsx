import { Link } from "react-router";
import { pullDetailPath, runPath } from "../../app/paths";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { useConfirm } from "../../components/ui/Dialog";
import { MenuButton, useMenu, type OpenMenu } from "../../components/ui/Menu";
import { useNotice } from "../../components/ui/Notice";
import { SortHeader } from "../../components/ui/SortHeader";
import { Timestamp } from "../../components/ui/Timestamp";
import { pullActions, type PullSummary } from "../../core/actions/pullActions";
import { toTsv, useCopy } from "../../core/copy";
import { sortRows, useSort } from "../../core/sorting";
import { useListSelection } from "../../core/useListSelection";
import { PULL_SORT, pullColumns } from "./columns";
import { useLinks } from "./useLinks";

function pullTable(pulls: PullSummary[]): string {
  return toTsv(
    ["Number", "Title", "State", "Source", "Target", "Author", "Checks", "Approvals", "Updated"],
    pulls.map((pull) => [
      String(pull.number),
      pull.title,
      pull.state,
      pull.source_branch,
      pull.target_branch,
      pull.author,
      pull.latest_run?.state ?? "",
      String(pull.review_summary.approval_count),
      pull.updated_at,
    ]),
  );
}

export function PullTable({ pulls, showState }: { pulls: PullSummary[]; showState: boolean }) {
  const { client, staticDemo } = useSession();
  const { repo, branchNames, canWrite, refresh } = useRepo();
  const { sort, toggle } = useSort("pulls", PULL_SORT);
  const rows = sortRows(pulls, sort, pullColumns);
  const menu = useMenu();
  const copy = useCopy();
  const notify = useNotice();
  const confirm = useConfirm();
  const links = useLinks();
  const selection = useListSelection(rows.map((pull) => String(pull.number)), {
    onOpen: (id) => links.go(pullDetailPath(repo, id)),
    onMenu: (id, element) => menu.openFrom(element, rowMenu(id)),
  });

  async function setState(list: PullSummary[], state: "open" | "closed") {
    const mutate = client.mutate;
    if (!mutate) return;
    const verb = state === "closed" ? "Close" : "Reopen";
    if (list.length > 1 && !await confirm({
      title: `${verb} pull requests`,
      message: `${verb} ${list.map((pull) => `#${pull.number}`).join(", ")}?`,
      confirmLabel: `${verb} ${list.length} pull requests`,
    })) return;
    try {
      for (const pull of list) await mutate(repo, `pulls/${pull.number}`, { state }, "PATCH");
      const what = list.length === 1 ? `#${list[0].number}` : `${list.length} pull requests`;
      notify(`${state === "closed" ? "Closed" : "Reopened"} ${what}.`);
    } finally {
      refresh();
    }
  }

  function rowMenu(id: string): OpenMenu {
    const ids = selection.selectForMenu(id);
    const chosen = rows.filter((pull) => ids.includes(String(pull.number)));
    return {
      label: chosen.length === 1 ? `#${chosen[0].number}` : `${chosen.length} pull requests`,
      items: pullActions(chosen, {
        ...links,
        repo,
        branchNames,
        canChange: canWrite && !staticDemo && Boolean(client.mutate),
        copy,
        copyTable: (list) => copy(pullTable(list), `${list.length} rows`),
        setState,
      }),
    };
  }

  const header = (column: string, label: string, className: string) => (
    <SortHeader column={column} label={label} sort={sort} onToggle={toggle} className={className} />
  );

  return (
    <section className="section-panel">
      <div className="table-scroll">
        <table className="data-table list-table" role="grid" aria-multiselectable="true" aria-label="Pull requests">
          <thead>
            <tr>
              {header("title", "Title", "cell-fill")}
              {showState && header("state", "State", "col-fit")}
              {header("branches", "Source → Target", "cell-fill col-mid")}
              {header("author", "Author", "col-fit col-wide")}
              {header("checks", "Checks", "col-fit col-mid")}
              {header("approvals", "Approvals", "col-fit col-wide")}
              {header("updated", "Updated", "col-fit col-wide")}
              <th className="col-menu" aria-label="Actions" />
            </tr>
          </thead>
          <tbody>
            {rows.map((pull) => {
              const id = String(pull.number);
              const branches = `${pull.source_branch} → ${pull.target_branch}`;
              const changes = pull.review_summary.changes_requested;
              return (
                <tr key={id} {...selection.rowProps(id)} onContextMenu={menu.contextMenuHandler(() => rowMenu(id))}>
                  <td className="cell-fill" title={pull.title}>
                    <Link to={pullDetailPath(repo, pull.number)} className="table-link">
                      #{pull.number} · {pull.title}
                    </Link>
                  </td>
                  {showState && (
                    <td className="col-fit">
                      <span className={`pill run-state-pill state-${pull.state}`}>{pull.state}</span>
                    </td>
                  )}
                  <td className="cell-fill col-mid mono" title={branches}>{branches}</td>
                  <td className="col-fit col-wide">{pull.author}</td>
                  <td className="col-fit col-mid">
                    {pull.latest_run && (
                      <Link
                        to={runPath(repo, pull.latest_run.id)}
                        className={`pill run-state-pill state-${pull.latest_run.state}`}
                      >
                        CI: {pull.latest_run.state}
                      </Link>
                    )}
                  </td>
                  <td className="col-fit col-wide">
                    {pull.review_summary.approval_count}
                    {changes.length > 0 && (
                      <span className="pill run-state-pill state-failed cell-note" title={changes.join(", ")}>
                        changes requested
                      </span>
                    )}
                  </td>
                  <td className="col-fit col-wide"><Timestamp value={pull.updated_at} /></td>
                  <td className="col-menu">
                    <MenuButton label={`Actions for #${pull.number}`} build={() => rowMenu(id)} />
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}
