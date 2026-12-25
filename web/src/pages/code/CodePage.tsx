import React, { useCallback, useMemo, useState, type FormEvent } from "react";
import { Link, useNavigate, useParams } from "react-router";
import {
  blobPath,
  commitsPath,
  splitRefPath,
  treePath,
} from "../../app/paths";
import { usePlugin } from "../../app/PluginsContext";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { Dialog } from "../../components/ui/Dialog";
import { GateSummaryStatus } from "../../components/diff/GateStatus";
import { Icon } from "../../components/ui/Icon";
import { MarkdownDocument } from "../../components/ui/MarkdownDocument";
import { PluginBoundary } from "../../components/ui/PluginBoundary";
import { RefPicker } from "../../components/ui/RefPicker";
import { EmptyState, ErrorState, LoadingState } from "../../components/ui/StatusMessage";
import { parseAuthor } from "../../core/author";
import type { StagedUploadFile } from "../../core/dropFiles";
import { listDirectory, pathBreadcrumbs } from "../../core/tree";
import { useResource } from "../../core/useResource";
import { AddFileMenu } from "./AddFileMenu";
import { ClonePopover } from "./ClonePopover";
import { DropZone } from "./DropZone";
import { UploadDialog } from "./UploadDialog";
import { ShareOffset, Timestamp } from "../../components/ui/Timestamp";

export const CodePage: React.FC = () => {
  const { client, mode, staticDemo } = useSession();
  const { repo, status, snapshots, branches, branchNames, defaultBranch, canWrite, version, refresh } = useRepo();
  const { CaseSummaryCard } = usePlugin("openfoam");
  const params = useParams();
  const navigate = useNavigate();

  const splat = params["*"] ?? "";
  const parsed = useMemo(() => {
    if (!splat) return { ref: defaultBranch, path: "" };
    return splitRefPath(splat, branchNames);
  }, [splat, branchNames, defaultBranch]);

  const activeRef = parsed.ref || defaultBranch || "HEAD";
  const activePath = parsed.path;

  const loadTree = useCallback(() => client.tree(repo, activeRef), [client, repo, activeRef, version]);
  const treeRes = useResource(loadTree, `tree:${repo}:${activeRef}`);

  const listing = useMemo(
    () => listDirectory(treeRes.data?.entries ?? [], activePath),
    [treeRes.data, activePath],
  );

  const loadReadme = useCallback(async () => {
    if (!listing.readmePath || !treeRes.data?.rev) return null;
    const file = await client.file(repo, treeRes.data.rev, listing.readmePath);
    return file.data.text();
  }, [client, repo, listing.readmePath, treeRes.data?.rev]);
  const readmeRes = useResource(listing.readmePath && treeRes.data?.rev ? loadReadme : null);

  const latestSnapshot = useMemo(() => {
    const revId = treeRes.data?.rev;
    if (!revId) return null;
    return snapshots?.snapshots.find((s) => s.id === revId) ?? snapshots?.snapshots[0] ?? null;
  }, [treeRes.data?.rev, snapshots]);

  const branchName = activeRef === "HEAD" ? status?.status.branch : activeRef;
  const branchObj = branches.find((b) => b.name === branchName);
  const isVirginBranch = branchName === status?.status.branch && status?.status.head_snapshot === null;
  const isAtBranchTip = Boolean(
    canWrite
    && client.mutate
    && branchName
    && treeRes.data
    && (treeRes.data.rev === null ? isVirginBranch : branchObj?.target === treeRes.data.rev),
  );

  const [createOpen, setCreateOpen] = useState(false);
  const [uploadOpen, setUploadOpen] = useState(false);
  const [stagedUpload, setStagedUpload] = useState<StagedUploadFile[] | undefined>(undefined);
  const [newFilePath, setNewFilePath] = useState("");
  const [newFileContent, setNewFileContent] = useState("");
  const [newFileMsg, setNewFileMsg] = useState("");
  const [saving, setSaving] = useState(false);
  const [saveError, setSaveError] = useState("");

  const existingPaths = useMemo(
    () => new Set((treeRes.data?.entries ?? []).map((e) => e.path)),
    [treeRes.data],
  );

  const openUploadWith = useCallback((files?: StagedUploadFile[]) => {
    setStagedUpload(files);
    setUploadOpen(true);
  }, []);

  async function handleCreateFile(event: FormEvent) {
    event.preventDefault();
    if (!isAtBranchTip || !client.mutate || !treeRes.data || saving) return;
    const cleanPath = newFilePath.trim().replace(/^\/+/, "");
    const message = newFileMsg.trim();
    if (!cleanPath || !message) {
      setSaveError("Enter both a file path and a commit message.");
      return;
    }
    if (treeRes.data.entries.some((e) => e.path === cleanPath)) {
      setSaveError("That path already exists. Open the file to edit it.");
      return;
    }
    setSaving(true);
    setSaveError("");
    try {
      const result = await client.mutate<{ snapshot_id: string }>(repo, "commits", {
        branch: branchName,
        parent: treeRes.data.rev,
        changes: [{ path: cleanPath, text: newFileContent }],
        message,
      });
      setCreateOpen(false);
      setNewFilePath("");
      setNewFileContent("");
      setNewFileMsg("");
      refresh();
      void navigate(blobPath(repo, branchName || result.snapshot_id, cleanPath));
    } catch (err) {
      setSaveError(err instanceof Error ? err.message : String(err));
    } finally {
      setSaving(false);
    }
  }

  const crumbs = pathBreadcrumbs(activePath);
  const linkRef = activeRef || treeRes.data?.rev || defaultBranch;

  return (
    <div className="page-container gh-page">
      <div className="code-toolbar">
        <div className="code-toolbar-left">
          <RefPicker
            ariaLabel="Browse branch or snapshot"
            value={activeRef}
            branches={branches}
            snapshots={snapshots?.snapshots ?? []}
            onChange={(nextRef) => void navigate(treePath(repo, nextRef, activePath))}
          />
          <Link to={commitsPath(repo, activeRef)} className="btn btn-sm">
            <Icon name="commit" size={14} />
            <span>Commits</span>
            {snapshots?.snapshots.length ? (
              <span className="count-badge">{snapshots.snapshots.length}</span>
            ) : null}
          </Link>
        </div>

        <div className="code-toolbar-right">
          {mode === "server" && !staticDemo && (
            <ClonePopover repo={repo} canWrite={canWrite} />
          )}
          {isAtBranchTip && (
            <AddFileMenu
              onCreateFile={() => {
                setNewFilePath(activePath ? `${activePath}/` : "");
                setSaveError("");
                setCreateOpen(true);
              }}
              onUploadPicked={(picked) => openUploadWith(picked)}
              onOpenUploadDialog={() => openUploadWith([])}
            />
          )}
        </div>
      </div>

      {crumbs.length > 0 && (
        <nav className="breadcrumbs" aria-label="Directory path">
          <Link to={treePath(repo, linkRef)} className="crumb-link mono">
            {repo}
          </Link>
          {crumbs.map((crumb, idx) => (
            <React.Fragment key={crumb.path}>
              <span className="crumb-sep" aria-hidden="true">/</span>
              {idx === crumbs.length - 1 ? (
                <span className="crumb-current mono">{crumb.name}</span>
              ) : (
                <Link to={treePath(repo, linkRef, crumb.path)} className="crumb-link mono">
                  {crumb.name}
                </Link>
              )}
            </React.Fragment>
          ))}
        </nav>
      )}

      {treeRes.error && (
        <ErrorState
          title="Could not load repository files"
          message={treeRes.error}
          onRetry={treeRes.reload}
        />
      )}

      {treeRes.loading && !treeRes.data && <LoadingState message="Loading files…" />}

      {treeRes.data && listing.isOpenFoamCase && treeRes.data.rev && CaseSummaryCard && (
        <PluginBoundary name="OpenFOAM case">
          <CaseSummaryCard rev={treeRes.data.rev} path={activePath} />
        </PluginBoundary>
      )}

      {treeRes.data && (
        <section className="section-panel file-browser-panel">
          <div className="snapshot-bar">
            {latestSnapshot ? (
              <>
                <div className="snapshot-bar-main">
                  {(() => {
                    const parsedAuthor = parseAuthor(latestSnapshot.author);
                    return (
                      <strong className="snapshot-author" title={parsedAuthor.email ?? undefined}>
                        {parsedAuthor.name}
                      </strong>
                    );
                  })()}
                  <span className="snapshot-msg" title={latestSnapshot.message}>
                    {latestSnapshot.message}
                  </span>
                </div>
                <div className="snapshot-bar-meta">
                  <GateSummaryStatus summary={latestSnapshot.gate_summary} />
                  <Link
                    to={commitsPath(repo, activeRef)}
                    className="mono snapshot-sha"
                    title={latestSnapshot.id}
                  >
                    {latestSnapshot.id.slice(0, 8)}
                  </Link>
                  <span className="snapshot-time">
                    <Timestamp value={latestSnapshot.timestamp} />
                  </span>
                </div>
              </>
            ) : (
              <div className="snapshot-bar-main">
                <span className="muted">No commits on {branchName ?? "this branch"} yet</span>
              </div>
            )}
          </div>

          {listing.directories.length === 0 && listing.files.length === 0 ? (
            <div className="empty-repo-stack">
              <EmptyState
                title={treeRes.data.rev === null ? "This repository is empty" : "Empty directory"}
                description={
                  isAtBranchTip
                    ? "Add a file to create your first snapshot."
                    : "No files found at this path."
                }
                action={
                  isAtBranchTip ? (
                    <div className="inline-actions">
                      <button
                        type="button"
                        className="btn btn-primary"
                        onClick={() => openUploadWith([])}
                      >
                        <Icon name="upload" size={14} />
                        <span>Upload files</span>
                      </button>
                      <button
                        type="button"
                        className="btn"
                        onClick={() => {
                          setNewFilePath(activePath ? `${activePath}/README.md` : "README.md");
                          setSaveError("");
                          setCreateOpen(true);
                        }}
                      >
                        <Icon name="plus" size={14} />
                        <span>Create a file</span>
                      </button>
                    </div>
                  ) : undefined
                }
              />
              {treeRes.data.rev === null && mode === "server" && !staticDemo && (
                <div className="empty-repo-push">
                  <h3>Push an existing repository</h3>
                  <pre className="clone-code mono">
                    {`talos remote add origin ${typeof window !== "undefined" ? window.location.origin : "https://talos.example.com"}/${encodeURIComponent(repo)}\ntalos push`}
                  </pre>
                </div>
              )}
            </div>
          ) : (
            <div className="table-scroll">
              <table className="data-table file-listing-table">
                <thead>
                  <tr>
                    <th>Name</th>
                    <th className="col-fit right">Type</th>
                  </tr>
                </thead>
                <tbody>
                  {activePath && (
                    <tr>
                      <td colSpan={2}>
                        <Link
                          to={treePath(
                            repo,
                            linkRef,
                            activePath.split("/").slice(0, -1).join("/"),
                          )}
                          className="file-row-link mono"
                        >
                          <Icon name="folder" size={15} />
                          <span>..</span>
                        </Link>
                      </td>
                    </tr>
                  )}
                  {listing.directories.map((dir) => (
                    <tr key={`dir:${dir.path}`}>
                      <td>
                        <Link to={treePath(repo, linkRef, dir.path)} className="file-row-link">
                          <Icon name="folder" size={15} />
                          <span>{dir.name}</span>
                          {dir.isOpenFoamCase && (
                            <span className="pill pill-accent">OpenFOAM case</span>
                          )}
                        </Link>
                      </td>
                      <td className="col-fit right muted">Folder</td>
                    </tr>
                  ))}
                  {listing.files.map((file) => {
                    const lower = file.name.toLowerCase();
                    const isCad =
                      lower.endsWith(".stl") ||
                      lower.endsWith(".step") ||
                      lower.endsWith(".stp") ||
                      lower.endsWith(".iges") ||
                      lower.endsWith(".igs");
                    const lock = status?.status.locks.find((l) => l.path === file.path);
                    return (
                      <tr key={file.path}>
                        <td>
                          <Link to={blobPath(repo, linkRef, file.path)} className="file-row-link">
                            <Icon name={isCad || /\.(ply|obj|ugrid)$/.test(lower) ? "cube" : "file"} size={15} />
                            <span>{file.name}</span>
                            {lock && (
                              <span
                                className="pill pill-warn mono"
                                title={lock.reason || `Locked by ${lock.owner}`}
                              >
                                locked · {lock.owner}
                              </span>
                            )}
                          </Link>
                        </td>
                        <td className="col-fit right muted mono">
                          {isCad
                            ? lower.endsWith(".stl")
                              ? "3D STL"
                              : "3D STEP"
                            : lower.endsWith(".yaml") || lower.endsWith(".yml")
                              ? "YAML"
                              : lower.endsWith(".json")
                                ? "JSON"
                                : lower.endsWith(".md")
                                  ? "Markdown"
                                  : lower.endsWith(".py")
                                    ? "Python"
                                    : lower.endsWith(".parquet")
                                      ? "Parquet"
                                      : lower.endsWith(".csv")
                                        ? "CSV"
                                        : file.name.includes(".")
                                          ? file.name.split(".").pop()!.toUpperCase()
                                          : "File"}
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </section>
      )}

      {listing.readmePath && readmeRes.data && (
        <section className="section-panel readme-card">
          <div className="section-panel-head">
            <span className="section-panel-title mono">{listing.readmePath}</span>
          </div>
          <div className="readme-body">
            <MarkdownDocument
              source={readmeRes.data}
              resolveHref={(href) => {
                if (!href || href.startsWith("#") || /^[a-z]+:/i.test(href)) return href;
                const [rawPath, hash] = href.split("#", 2);
                const baseParts = activePath ? activePath.split("/").filter(Boolean) : [];
                for (const seg of rawPath.split("/")) {
                  if (!seg || seg === ".") continue;
                  if (seg === "..") baseParts.pop();
                  else baseParts.push(seg);
                }
                const target = baseParts.join("/");
                const isDir = !target || !existingPaths.has(target);
                const resolved = isDir ? treePath(repo, linkRef, target) : blobPath(repo, linkRef, target);
                return hash ? `${resolved}#${hash}` : resolved;
              }}
            />
          </div>
        </section>
      )}

      <Dialog
        open={createOpen}
        title="Create new file"
        description={`Commit directly to ${branchName ?? "current branch"}.`}
        onClose={() => setCreateOpen(false)}
        wide
      >
        <form className="account-form" onSubmit={(event) => void handleCreateFile(event)}>
          <label className="form-field">
            <span>File path</span>
            <input
              type="text"
              value={newFilePath}
              onChange={(event) => setNewFilePath(event.target.value)}
              placeholder="README.md"
              required
              disabled={saving}
              autoFocus
            />
          </label>
          <label className="form-field">
            <span>Contents</span>
            <textarea
              className="form-textarea mono"
              rows={10}
              value={newFileContent}
              onChange={(event) => setNewFileContent(event.target.value)}
              disabled={saving}
            />
          </label>
          <label className="form-field">
            <span>Commit message</span>
            <input
              type="text"
              value={newFileMsg}
              onChange={(event) => setNewFileMsg(event.target.value)}
              placeholder="Add file"
              required
              maxLength={4096}
              disabled={saving}
            />
          </label>
          <ShareOffset disabled={saving} />
          {saveError && <p className="form-error" role="alert">{saveError}</p>}
          <div className="modal-actions">
            <button type="button" className="btn" onClick={() => setCreateOpen(false)} disabled={saving}>
              Cancel
            </button>
            <button type="submit" className="btn btn-primary" disabled={saving}>
              {saving ? "Committing…" : "Commit file"}
            </button>
          </div>
        </form>
      </Dialog>
      <DropZone enabled={isAtBranchTip} onDropFiles={(dropped) => openUploadWith(dropped)} />

      <UploadDialog
        open={uploadOpen}
        repo={repo}
        branch={branchName || defaultBranch}
        parent={treeRes.data?.rev ?? null}
        targetDir={activePath}
        existingPaths={existingPaths}
        initialFiles={stagedUpload}
        client={client}
        onClose={() => setUploadOpen(false)}
        onUploaded={(response) => {
          refresh();
          treeRes.reload();
          if (response.files.length === 1 && response.files[0].path.toLowerCase().endsWith(".stl")) {
            void navigate(blobPath(repo, branchName || response.snapshot_id, response.files[0].path));
          }
        }}
      />
    </div>
  );
};
