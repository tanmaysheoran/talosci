import { Link } from "react-router";
import { treePath } from "../../app/paths";
import { useRepo } from "../../app/RepoContext";
import { useConfirm } from "../../components/ui/Dialog";
import { useFormDialog } from "../../components/ui/FormDialog";
import { useNotice } from "../../components/ui/Notice";
import { SortHeader } from "../../components/ui/SortHeader";
import { Timestamp } from "../../components/ui/Timestamp";
import { branchMenu, defaultBranchOrder } from "../../core/actions/branchActions";
import { parseAuthor } from "../../core/author";
import { sortRows, useSort } from "../../core/sorting";
import type { BranchInfo, SnapshotLogEntry } from "../../types";
import { useRefCommands } from "./useRefCommands";
import { useRowMenu } from "./useRowMenu";

const DEFAULT_ORDER = { column: "default", direction: "asc" } as const;
const STRATEGIES = [
  { value: "default", label: "Automatic" },
  { value: "ff-only", label: "Fast-forward only" },
  { value: "no-ff", label: "Create merge snapshot" },
  { value: "squash", label: "Squash and commit" },
];

export function BranchTable({ branches, snapshots, pendingBranches }: {
  branches: BranchInfo[];
  snapshots: SnapshotLogEntry[];
  pendingBranches: ReadonlySet<string>;
}) {
  const { repo } = useRepo();
  const refs = useRefCommands();
  const ask = useFormDialog();
  const confirm = useConfirm();
  const notify = useNotice();
  const { sort, toggle } = useSort("branches", DEFAULT_ORDER);
  const tips = new Map(snapshots.map((entry) => [entry.id, entry]));
  const updatedAt = (branch: BranchInfo) => {
    const tip = tips.get(branch.target);
    return tip ? Date.parse(tip.timestamp) : undefined;
  };
  const rows = sortRows(defaultBranchOrder(branches, updatedAt), sort, {
    name: (branch) => branch.name,
    tip: (branch) => branch.target,
    message: (branch) => tips.get(branch.target)?.message,
    author: (branch) => tips.get(branch.target)?.author,
    updated: updatedAt,
  });

  const rename = (name: string) => ask({
    title: `Rename ${name}`,
    fields: [{ name: "name", label: "New name", initial: name, required: true, mono: true, selectStem: true }],
    submitLabel: "Rename",
    onSubmit: async (values) => {
      const next = values.name.trim();
      if (next === name) return;
      await refs.send("branches/rename", { old: name, new: next });
      notify(`Renamed ${name} to ${next}.`);
    },
  });

  const mergeInto = (source: string, targets: string[]) => ask({
    title: `Merge ${source}`,
    fields: [
      {
        name: "branch",
        label: "Into",
        mono: true,
        options: targets.map((name) => ({ value: name, label: name })),
        initial: targets.includes(refs.permissions.defaultBranch) ? refs.permissions.defaultBranch : targets[0],
      },
      { name: "strategy", label: "Strategy", options: STRATEGIES },
    ],
    submitLabel: "Merge branch",
    onSubmit: async ({ branch, strategy }) => {
      const result = await refs.send<{ status: string }>("merge", { branch, source, strategy });
      notify(result.status === "conflict"
        ? `Merging ${source} into ${branch} has conflicts. Resolve them at the top of this page.`
        : `Merge: ${result.status.replaceAll("_", " ")}.`);
    },
  });

  const remove = async (name: string) => {
    if (!await confirm({ title: "Delete branch", message: `Delete branch "${name}"?`, confirmLabel: "Delete", danger: true })) return;
    await refs.send(`branches?name=${encodeURIComponent(name)}`, undefined, "DELETE");
    notify(`Deleted ${name}.`);
  };

  const mayRename = (name: string) => build([branches.find((branch) => branch.name === name)!])
    .some((item) => "id" in item && item.id === "rename" && !item.disabled);

  function build(picked: BranchInfo[]) {
    return branchMenu(picked, {
      ...refs.permissions,
      restricted: refs.restricted,
      branchNames: branches.map(({ name }) => name),
      pendingBranches,
      updatedAt,
    }, { ...refs, mergeInto, rename, remove });
  }

  const list = useRowMenu({
    rows,
    idOf: ({ name }) => name,
    nameOf: ({ name }) => name,
    plural: "branches",
    build,
    onOpen: refs.permissions.canOpenFiles ? ({ name }) => refs.openFiles(name) : undefined,
    onKey: (event, { name }) => {
      if (event.key !== "F2" || !mayRename(name)) return;
      event.preventDefault();
      void rename(name);
    },
  });
  const header = { sort, onToggle: toggle };

  return (
    <section className="section-panel">
      <div className="section-panel-head">
        <h2 className="section-panel-title refs-title">Branches ({branches.length})</h2>
        {sort.column !== "default" && (
          <button type="button" className="btn btn-sm" onClick={() => toggle("default")}>Default order</button>
        )}
      </div>
      <div className="table-scroll">
        <table className="data-table refs-table" role="grid" aria-multiselectable="true" aria-label="Branches">
          <thead>
            <tr>
              <SortHeader column="name" label="Name" {...header} />
              <SortHeader column="tip" label="Tip" className="col-fit refs-extra" {...header} />
              <SortHeader column="message" label="Last commit message" {...header} />
              <SortHeader column="author" label="Author" className="col-fit refs-extra" {...header} />
              <SortHeader column="updated" label="Updated" className="col-fit refs-extra" {...header} />
              <th className="col-menu" aria-label="Actions" />
            </tr>
          </thead>
          <tbody>
            {rows.map((branch) => {
              const tip = tips.get(branch.target);
              return (
                <tr key={branch.name} {...list.rowProps(branch.name)}>
                  <td className="mono refs-name">
                    {refs.permissions.canOpenFiles
                      ? <Link className="table-link" to={treePath(repo, branch.name)}>{branch.name}</Link>
                      : branch.name}
                    {branch.is_current && <small className="branch-current">current</small>}
                  </td>
                  <td className="col-fit mono refs-extra">{branch.target.slice(0, 10)}</td>
                  <td className="refs-clip" title={tip?.message}>{tip?.message ?? "—"}</td>
                  <td className="col-fit muted refs-extra">{tip ? parseAuthor(tip.author).name : "—"}</td>
                  <td className="col-fit muted refs-extra">{tip ? <Timestamp value={tip.timestamp} /> : "—"}</td>
                  <td className="col-menu">{list.button(branch.name, `Actions for ${branch.name}`)}</td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </section>
  );
}
