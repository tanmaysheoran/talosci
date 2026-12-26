import { StrictMode, useState } from "react";
import { createRoot } from "react-dom/client";
import { ConfirmProvider, Dialog, useConfirm } from "../src/components/ui/Dialog";
import { FormDialogProvider, useFormDialog } from "../src/components/ui/FormDialog";
import { MenuButton, menuGroups, MenuProvider, useMenu, type OpenMenu } from "../src/components/ui/Menu";
import { NoticeProvider } from "../src/components/ui/Notice";
import { SortHeader } from "../src/components/ui/SortHeader";
import { useCopy } from "../src/core/copy";
import { useShortcut, useShortcutList } from "../src/core/shortcuts";
import { sortRows, useSort } from "../src/core/sorting";
import { useListSelection } from "../src/core/useListSelection";
import "../src/styles.css";

const FILES = ["part10.stl", "part2.stl", "part1.stl", "case.yaml", "wing.step", "notes.md"];

function Workbench() {
  const [files, setFiles] = useState(FILES);
  const [log, setLog] = useState("");
  const [dialog, setDialog] = useState(false);
  const { sort, toggle } = useSort("harness", { column: "name", direction: "asc" });
  const rows = sortRows(files, sort, { name: (file) => file });
  const menu = useMenu();
  const copy = useCopy();
  const confirm = useConfirm();
  const ask = useFormDialog();
  const shortcuts = useShortcutList();

  const remove = async (ids: string[]) => {
    const accepted = await confirm({ title: "Delete files", message: ids.join(", "), confirmLabel: "Delete", danger: true });
    if (accepted) setFiles((current) => current.filter((file) => !ids.includes(file)));
  };
  const rename = (id: string) => ask({
    title: "Rename file",
    fields: [{ name: "path", label: "Path", initial: id, required: true, mono: true, selectStem: true }],
    submitLabel: "Rename",
    onSubmit: async ({ path }) => {
      await new Promise((resolve) => setTimeout(resolve, 60));
      if (files.includes(path)) throw new Error(`${path} already exists.`);
      setFiles((current) => current.map((file) => (file === id ? path : file)));
    },
  });

  const selection = useListSelection(rows, {
    onOpen: (id) => setLog(`open ${id}`),
    onMenu: (id, element) => menu.openFrom(element, rowMenu(id)),
    onKey: (event, id) => {
      if (event.key !== "F2") return;
      event.preventDefault();
      void rename(id);
    },
  });

  function rowMenu(id: string): OpenMenu {
    const ids = selection.selectForMenu(id);
    const one = ids.length === 1;
    return {
      label: one ? id : `${ids.length} files`,
      items: menuGroups(
        [one && { id: "open", label: "Open", hint: "Enter", onSelect: () => setLog(`open ${id}`) }],
        [{ id: "copy", label: one ? "Copy path" : `Copy ${ids.length} paths`, onSelect: () => copy(ids.join("\n"), one ? "path" : `${ids.length} paths`) }],
        [
          one && { id: "rename", label: "Rename…", hint: "F2", onSelect: () => rename(id) },
          one && { id: "restore", label: "Restore", disabled: "This is the current version.", onSelect: () => setLog("restored") },
          { id: "fail", label: "Fail", onSelect: () => Promise.reject(new Error("The server refused.")) },
        ],
        [{ id: "delete", label: one ? "Delete…" : `Delete ${ids.length} files…`, danger: true, onSelect: () => remove(ids) }],
      ),
    };
  }

  const longMenu: OpenMenu = {
    label: "Many",
    items: Array.from({ length: 60 }, (_, index) => ({
      id: `item-${index}`,
      label: `Item ${index}`,
      checked: index % 2 === 0,
      onSelect: () => setLog(`item ${index}`),
    })),
  };

  useShortcut("mod+k", "Search", () => setLog("search"));
  useShortcut("g c", "Go to code", () => setLog("go code"));
  useShortcut("?", "Show shortcuts", () => setLog(shortcuts.map(({ combo }) => combo).join(", ")));

  return (
    <main className="page-container">
      <button type="button" className="btn" onClick={() => setDialog(true)}>Open dialog</button>
      <input aria-label="Filter" />
      <section className="section-panel">
        <table className="data-table" role="grid" aria-multiselectable="true" aria-label="Files">
          <thead>
            <tr>
              <SortHeader column="name" label="Name" sort={sort} onToggle={toggle} />
              <th className="col-menu" aria-label="Actions" />
            </tr>
          </thead>
          <tbody>
            {rows.map((file) => (
              <tr key={file} {...selection.rowProps(file)} onContextMenu={menu.contextMenuHandler(() => rowMenu(file))}>
                <td className="mono"><a className="table-link" href={`#${file}`}>{file}</a> <span>text of {file}</span></td>
                <td className="col-menu"><MenuButton label={`Actions for ${file}`} build={() => rowMenu(file)} /></td>
              </tr>
            ))}
          </tbody>
        </table>
      </section>
      <button type="button" className="btn">After table</button>
      <MenuButton label="Many" build={() => longMenu} />
      <p data-testid="log">{log}</p>
      <p data-testid="selected">{[...selection.selected].sort().join(" ")}</p>
      <Dialog open={dialog} title="Outer" onClose={() => setDialog(false)} footer={<button type="button" className="btn">Last</button>}>
        <button type="button" className="btn" onClick={() => void rename("part1.stl")}>Rename inside</button>
        <MenuButton label="Dialog menu" build={() => rowMenu("part1.stl")} />
      </Dialog>
    </main>
  );
}

createRoot(document.getElementById("root")!).render(
  <StrictMode>
    <NoticeProvider>
      <ConfirmProvider>
        <FormDialogProvider>
          <MenuProvider>
            <Workbench />
          </MenuProvider>
        </FormDialogProvider>
      </ConfirmProvider>
    </NoticeProvider>
  </StrictMode>,
);
