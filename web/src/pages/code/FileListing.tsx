import { useEffect, useMemo, useRef, useState } from "react";
import { Link, useLocation } from "react-router";
import { blobPath, treePath } from "../../app/paths";
import { Icon } from "../../components/ui/Icon";
import { MenuButton, useMenu, type OpenMenu } from "../../components/ui/Menu";
import { SortHeader } from "../../components/ui/SortHeader";
import { folderMenu, type FileAccess, type FileLockInfo, type FolderCommands } from "../../core/actions/fileActions";
import { nextSort, useSort, type SortState } from "../../core/sorting";
import {
  indexFiles,
  parentFolder,
  relativePath,
  searchFiles,
  type DirectoryListing,
  type ListingItem,
  type TreeEntry,
} from "../../core/tree";
import { useListSelection } from "../../core/useListSelection";
import { itemType, sizeLabel } from "./fileTypes";
import { MATCH_STEP, NAME_ORDER, ROW_STEP, sortItems, sortListing } from "./listing";
import type { FileActions } from "./useFileActions";
import { useFileDrag } from "./useFileDrag";

const BY_RELEVANCE: SortState = { column: "", direction: "asc" };

function LockCell({ item, locks }: { item: ListingItem; locks: ReadonlyMap<string, FileLockInfo> }) {
  if (item.kind === "file") {
    const lock = locks.get(item.path);
    return <td className="col-fit" title={lock?.reason || undefined}>{lock?.owner}</td>;
  }
  const count = [...locks.keys()].filter((path) => path.startsWith(`${item.path}/`)).length;
  return <td className="col-fit muted">{count > 0 && `${count} locked`}</td>;
}

export function FileListing({
  repo, rev, folder, query, entries, listing, access, actions, folderCommands, dropTarget, onDropTarget, onOpen,
}: {
  repo: string;
  rev: string;
  folder: string;
  query: string;
  entries: readonly TreeEntry[];
  listing: DirectoryListing;
  access: FileAccess;
  actions: FileActions;
  folderCommands: Omit<FolderCommands, "selectAll">;
  dropTarget: string | null;
  onDropTarget: (folder: string | null) => void;
  onOpen: (path: string) => void;
}) {
  const { locks } = actions;
  const searching = query.trim() !== "";
  const { sort, toggle } = useSort("files", NAME_ORDER);
  const [matchSort, setMatchSort] = useState<SortState | null>(null);
  if (!searching && matchSort) setMatchSort(null);
  const [shown, setShown] = useState({ query, steps: 1 });
  const body = useRef<HTMLTableSectionElement>(null);
  const focusedAt = useRef("");
  const location = useLocation();
  const menu = useMenu();

  const index = useMemo(() => (searching ? indexFiles(entries) : []), [searching, entries]);
  const matches = useMemo(() => searchFiles(index, query, folder), [index, query, folder]);
  const items = useMemo<ListingItem[]>(() => {
    if (!searching) return sortListing(listing, sort);
    return matchSort ? sortItems(matches, matchSort) : matches;
  }, [searching, listing, sort, matches, matchSort]);

  const steps = shown.query === query ? shown.steps : 1;
  const step = searching ? MATCH_STEP : ROW_STEP;
  const rows = useMemo(() => items.slice(0, step * steps), [items, step, steps]);
  const hidden = items.length - rows.length;
  const ids = useMemo(() => rows.map(({ path }) => path), [rows]);
  const showLocks = useMemo(
    () => locks.size > 0 && rows.some(({ kind, path }) =>
      (kind === "file" ? locks.has(path) : [...locks.keys()].some((locked) => locked.startsWith(`${path}/`)))),
    [locks, rows],
  );

  const selection = useListSelection(ids, {
    onOpen,
    onMenu: (id, element) => menu.openFrom(element, rowMenu(id)),
    onKey: (event, id) => {
      const mod = event.ctrlKey || event.metaKey;
      const chosen = selection.selected.size > 0 ? ids.filter((path) => selection.isSelected(path)) : [id];
      if (event.key === "F2" && !mod) actions.run(chosen, ["rename", "move"]);
      else if (event.key === "Delete" && !mod) actions.run(chosen, ["delete"]);
      else if (event.key.toLowerCase() === "c" && mod && !event.shiftKey && !window.getSelection()?.toString()) {
        actions.run(chosen, ["copy-path"]);
      } else return;
      event.preventDefault();
    },
  });
  const drag = useFileDrag({ enabled: access.state === "write", onTarget: onDropTarget, onMove: actions.move });

  function rowMenu(id: string): OpenMenu {
    return actions.menu(selection.selectForMenu(id));
  }

  const panelMenu = (): OpenMenu => ({
    label: folder || repo,
    items: folderMenu(folder, rows.length, access, { ...folderCommands, selectAll: selection.selectAll }),
  });
  const openPanelMenu = menu.contextMenuHandler(panelMenu);

  const focusPath = (location.state as { focusPath?: string } | null)?.focusPath;
  useEffect(() => {
    if (focusPath === undefined || focusedAt.current === location.key || rows.length === 0) return;
    focusedAt.current = location.key;
    const wanted = focusPath ? `[data-row-id="${CSS.escape(focusPath)}"]` : "[data-row-id]";
    body.current?.querySelector<HTMLElement>(wanted)?.focus();
  }, [focusPath, location.key, rows]);

  const headerSort = searching ? matchSort ?? BY_RELEVANCE : sort;
  const onSort = searching
    ? (column: string) => setMatchSort(nextSort(matchSort ?? BY_RELEVANCE, column, NAME_ORDER))
    : toggle;
  const header = (column: string, label: string, className?: string) => (
    <SortHeader column={column} label={label} sort={headerSort} onToggle={onSort} className={className} />
  );
  const parent = parentFolder(folder);

  return (
    <div
      onContextMenu={(event) => {
        if (!(event.target as Element).closest("a, button")) openPanelMenu(event);
      }}
    >
      <div className="table-scroll">
        <table
          className="data-table file-listing-table"
          role="grid"
          aria-multiselectable="true"
          aria-label={searching ? "Matching files" : "Files"}
        >
          <thead>
            <tr>
              {header("name", "Name")}
              {header("type", "Type", "col-fit col-type")}
              {header("size", "Size", "col-fit right col-size")}
              {showLocks && <th className="col-fit">Locked by</th>}
              <th className="col-menu"><MenuButton label="Folder actions" build={panelMenu} /></th>
            </tr>
          </thead>
          <tbody ref={body}>
            {folder && !searching && (
              <tr
                className={dropTarget === parent ? "is-drop-target" : undefined}
                {...drag.target(parent)}
              >
                <td colSpan={showLocks ? 5 : 4}>
                  <Link to={treePath(repo, rev, parent)} state={{ focusPath: folder }} className="file-row-link mono">
                    <Icon name="folder" size={15} />
                    <span>..</span>
                  </Link>
                </td>
              </tr>
            )}
            {rows.map((item) => {
              const { path, kind } = item;
              const type = itemType(item);
              return (
                <tr
                  key={path}
                  className={dropTarget === path && kind === "folder" ? "is-drop-target" : undefined}
                  {...selection.rowProps(path)}
                  {...drag.source(() => selection.selectForMenu(path))}
                  {...(kind === "folder" ? drag.target(path) : {})}
                  onContextMenu={menu.contextMenuHandler(() => rowMenu(path))}
                >
                  <td>
                    <Link to={kind === "file" ? blobPath(repo, rev, path) : treePath(repo, rev, path)} className="file-row-link">
                      <Icon name={type.icon} size={15} />
                      <span>{searching ? relativePath(folder, path) : item.name}</span>
                    </Link>
                    {kind === "folder" && item.isOpenFoamCase && (
                      <span className="pill pill-accent">OpenFOAM case</span>
                    )}
                  </td>
                  <td className="col-fit col-type muted">{type.label}</td>
                  <td
                    className="col-fit col-size right mono muted"
                    title={typeof item.size === "number" ? `${item.size.toLocaleString("en")} bytes` : undefined}
                  >
                    {sizeLabel(item.size)}
                  </td>
                  {showLocks && <LockCell item={item} locks={locks} />}
                  <td className="col-menu">
                    <MenuButton label={`Actions for ${item.name}`} build={() => rowMenu(path)} />
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
      {searching && matches.length === 0 && <p className="listing-foot muted">No files match.</p>}
      {hidden > 0 && (
        <div className="listing-foot">
          <span className="muted">{hidden.toLocaleString("en")} more {searching ? "match" : "not shown"}</span>
          <button type="button" className="btn btn-sm" onClick={() => setShown({ query, steps: steps + 1 })}>
            Show {Math.min(hidden, step).toLocaleString("en")} more
          </button>
        </div>
      )}
    </div>
  );
}
