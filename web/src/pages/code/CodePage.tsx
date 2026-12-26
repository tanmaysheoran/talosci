import { useMemo, useRef, useState, type KeyboardEvent } from "react";
import { useNavigate, useParams } from "react-router";
import { blobPath, splitRefPath, treePath } from "../../app/paths";
import { usePlugin } from "../../app/PluginsContext";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { PluginBoundary } from "../../components/ui/PluginBoundary";
import { ErrorState, LoadingState } from "../../components/ui/StatusMessage";
import { useCopy } from "../../core/copy";
import { useShortcut } from "../../core/shortcuts";
import { joinPath, listDirectory, parentFolder } from "../../core/tree";
import { CodeToolbar } from "./CodeToolbar";
import { CreateFileDialog } from "./CreateFileDialog";
import { EmptyFolder } from "./EmptyFolder";
import { FileListing } from "./FileListing";
import { PathBreadcrumbs } from "./PathBreadcrumbs";
import { ReadmePanel } from "./ReadmePanel";
import { SnapshotBar } from "./SnapshotBar";
import { useBranchAccess } from "./useBranchAccess";
import { useFileActions } from "./useFileActions";
import { useSnapshotTree } from "./useSnapshotTree";
import { useUploads } from "./useUploads";

export function CodePage() {
  const { client, mode, staticDemo } = useSession();
  const { repo, snapshots, branchNames, defaultBranch, refresh } = useRepo();
  const { CaseSummaryCard } = usePlugin("openfoam");
  const navigate = useNavigate();
  const copy = useCopy();
  const filterInput = useRef<HTMLInputElement>(null);
  const panel = useRef<HTMLElement>(null);

  const splat = useParams()["*"] ?? "";
  const parsed = useMemo(() => splitRefPath(splat, branchNames), [splat, branchNames]);
  const rev = parsed.ref || defaultBranch || "HEAD";
  const folder = parsed.path;
  const place = `${repo}/${rev}/${folder}`;

  const { tree, error, loading, reload } = useSnapshotTree(rev, { sizes: true });
  const { branch, access } = useBranchAccess(rev, tree?.rev);
  const writable = access.state === "write";
  const listing = useMemo(() => listDirectory(tree?.entries ?? [], folder), [tree, folder]);
  const paths = useMemo(() => new Set(tree?.entries.map(({ path }) => path)), [tree]);
  const snapshot = useMemo(
    () => (tree?.rev && (snapshots?.snapshots.find(({ id }) => id === tree.rev) ?? snapshots?.snapshots[0])) || null,
    [tree, snapshots],
  );

  const [filter, setFilter] = useState({ place, query: "" });
  const query = filter.place === place ? filter.query : "";
  const setQuery = (next: string) => setFilter({ place, query: next });
  const [newFile, setNewFile] = useState<string | null>(null);
  const [dropTarget, setDropTarget] = useState<string | null>(null);

  const openFolder = (path: string, focusPath = "") => void navigate(treePath(repo, rev, path), { state: { focusPath } });
  const openPath = (path: string) => {
    if (paths.has(path)) void navigate(blobPath(repo, rev, path));
    else openFolder(path);
  };
  const goUp = () => openFolder(parentFolder(folder), folder);
  const createIn = (path: string) => setNewFile(path ? `${path}/` : "");

  const uploads = useUploads({
    enabled: writable,
    repo,
    branch: branch || defaultBranch,
    parent: tree?.rev ?? null,
    folder,
    paths,
    dropTarget,
    onDropTarget: setDropTarget,
    onUploaded: ({ files, snapshot_id: created }) => {
      refresh();
      if (files.length === 1 && files[0].path.toLowerCase().endsWith(".stl")) {
        void navigate(blobPath(repo, branch || created, files[0].path));
      }
    },
  });

  const actions = useFileActions({
    rev,
    branch,
    access,
    tree,
    folder,
    open: ({ path }) => openPath(path),
    uploadTo: (path) => uploads.openDialog(path),
    newFileIn: createIn,
    onCommitted: ({ folder: remaining }) => {
      if (remaining !== folder) void navigate(treePath(repo, rev, remaining));
    },
  });

  useShortcut("/", "Filter files", () => filterInput.current?.select());
  useShortcut("backspace", "Parent folder", goUp, folder !== "");
  useShortcut("alt+arrowup", "Parent folder", goUp, folder !== "");

  const onFilterKey = (event: KeyboardEvent<HTMLInputElement>) => {
    const row = panel.current?.querySelector<HTMLElement>("[data-row-id]");
    if (event.key === "Escape") {
      if (query) setQuery("");
      else event.currentTarget.blur();
    } else if (event.key === "ArrowDown") {
      row?.focus();
    } else if (event.key === "Enter" && query.trim() && row?.dataset.rowId) {
      openPath(row.dataset.rowId);
    } else return;
    event.preventDefault();
  };

  const empty = listing.directories.length === 0 && listing.files.length === 0;

  return (
    <div className="page-container gh-page">
      <CodeToolbar
        rev={rev}
        folder={folder}
        writable={writable}
        query={query}
        filterInput={filterInput}
        uploads={uploads}
        onQuery={setQuery}
        onFilterKey={onFilterKey}
        onRev={(next) => void navigate(treePath(repo, next, folder))}
        onCreateFile={() => createIn(folder)}
      />

      {folder && <PathBreadcrumbs label="Directory path" repo={repo} rev={rev} path={folder} />}
      {error && <ErrorState title="Could not load repository files" message={error} onRetry={reload} />}
      {loading && !tree && <LoadingState message="Loading files…" />}

      {tree?.rev && listing.isOpenFoamCase && CaseSummaryCard && (
        <PluginBoundary name="OpenFOAM case">
          <CaseSummaryCard rev={tree.rev} path={folder} />
        </PluginBoundary>
      )}

      {tree && (
        <section ref={panel} className="section-panel file-browser-panel">
          <SnapshotBar repo={repo} rev={rev} branch={branch} snapshot={snapshot} />
          {empty && !query.trim() ? (
            <EmptyFolder
              unborn={tree.rev === null}
              writable={writable}
              pushUrl={mode === "server" && !staticDemo
                ? `${window.location.origin}/${encodeURIComponent(repo)}`
                : undefined}
              onUpload={() => uploads.openDialog(folder)}
              onCreate={() => setNewFile(joinPath(folder, "README.md"))}
            />
          ) : (
            <FileListing
              key={place}
              repo={repo}
              rev={rev}
              folder={folder}
              query={query}
              entries={tree.entries}
              listing={listing}
              access={access}
              actions={actions}
              folderCommands={{
                newFile: () => createIn(folder),
                uploadFiles: uploads.pickFiles,
                uploadFolder: uploads.pickFolder,
                copyPath: () => copy(folder, "folder path"),
              }}
              dropTarget={dropTarget}
              onDropTarget={setDropTarget}
              onOpen={openPath}
            />
          )}
        </section>
      )}

      {listing.readmePath && tree?.rev && !query.trim() && (
        <ReadmePanel
          key={listing.readmePath}
          repo={repo}
          rev={rev}
          snapshot={tree.rev}
          path={listing.readmePath}
          folder={folder}
          existingPaths={paths}
        />
      )}

      <CreateFileDialog
        initialPath={newFile}
        repo={repo}
        branch={branch}
        parent={tree?.rev ?? null}
        existingPaths={paths}
        client={client}
        onClose={() => setNewFile(null)}
        onCreated={(path, created) => {
          refresh();
          void navigate(blobPath(repo, branch || created, path));
        }}
      />
      {uploads.elements}
      {actions.dialog}
    </div>
  );
}
