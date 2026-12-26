import React, { useMemo, useState } from "react";
import { Link, useNavigate, useParams } from "react-router";
import { blobPath, commitsPath, splitRefPath, treePath } from "../../app/paths";
import { usePlugin } from "../../app/PluginsContext";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { useTheme } from "../../app/ThemeContext";
import { Icon } from "../../components/ui/Icon";
import { MenuButton } from "../../components/ui/Menu";
import { PluginBoundary } from "../../components/ui/PluginBoundary";
import type { FileAccess } from "../../core/actions/fileActions";
import { usesFormatPreview } from "../../core/formatPreview";
import { useShortcut } from "../../core/shortcuts";
import { baseName, parentFolder } from "../../core/tree";
import { FileTab } from "../../viewers/files/FileTab";
import { ModelPage } from "./ModelPage";
import { PathBreadcrumbs } from "./PathBreadcrumbs";
import { useBranchAccess } from "./useBranchAccess";
import { useFileActions } from "./useFileActions";
import { useSnapshotTree } from "./useSnapshotTree";

const EDITING: FileAccess = { state: "blocked", reason: "Commit or cancel your edit first." };

export const BlobPage: React.FC = () => {
  const { client, session, mode } = useSession();
  const { repo, status, branchNames, defaultBranch, defaultBase, defaultHead, role, version, refresh } = useRepo();
  const { theme } = useTheme();
  const { TrackVehiclePreview } = usePlugin("lapsim");
  const navigate = useNavigate();
  const params = useParams();
  const [editedPath, setEditedPath] = useState("");
  const [rawView, setRawView] = useState(false);

  const splat = params["*"] ?? "";
  const { ref, path } = useMemo(
    () => splitRefPath(splat, branchNames),
    [splat, branchNames],
  );
  const activeRef = ref || defaultBranch || "HEAD";
  const lowerPath = path.toLowerCase();
  const isCadModel =
    lowerPath.endsWith(".stl") ||
    lowerPath.endsWith(".step") ||
    lowerPath.endsWith(".stp") ||
    lowerPath.endsWith(".iges") ||
    lowerPath.endsWith(".igs");
  const downloadHref = client.fileUrl ? client.fileUrl(repo, activeRef, path) : undefined;

  const { tree } = useSnapshotTree(activeRef);
  const { branch, access } = useBranchAccess(activeRef, tree?.rev);
  const actions = useFileActions({
    rev: activeRef,
    branch,
    access: editedPath === path && access.state === "write" ? EDITING : access,
    tree,
    folder: parentFolder(path),
    onCommitted: ({ to, folder }) =>
      void navigate(to ? blobPath(repo, activeRef, to) : treePath(repo, activeRef, folder), { replace: true }),
  });
  useShortcut("f2", "Rename or move file", () => actions.run([path], ["rename"]), access.state !== "none");
  useShortcut("delete", "Delete file", () => actions.run([path], ["delete"]), access.state !== "none");

  const isLapSimAsset =
    lowerPath.endsWith("vehicle.yaml") ||
    lowerPath.endsWith("vehicle.yml") ||
    /^tracks\/.+\.(json|yaml|yml|csv|gpx)$/i.test(path);

  return (
    <div className="page-container gh-page">
      <div className="blob-header">
        <PathBreadcrumbs label="File path" repo={repo} rev={activeRef} path={path} />

        <div className="blob-header-actions">
          <span className="pill mono">{activeRef.length === 64 ? activeRef.slice(0, 10) : activeRef}</span>
          {isCadModel && (
            <div className="cad-seg-bar" role="group" aria-label="Model view mode">
              <button
                type="button"
                className={`cad-seg-btn ${!rawView ? "is-active" : ""}`}
                onClick={() => setRawView(false)}
              >
                Analysis
              </button>
              <button
                type="button"
                className={`cad-seg-btn ${rawView ? "is-active" : ""}`}
                onClick={() => setRawView(true)}
              >
                File &amp; lock
              </button>
            </div>
          )}
          {!isCadModel && !(client.formatReport && usesFormatPreview(path)) && downloadHref && (
            <a href={downloadHref} download={baseName(path)} className="btn btn-sm">
              <Icon name="download" size={14} />
              <span>Download</span>
            </a>
          )}
          <Link
            to={`${commitsPath(repo, activeRef)}?path=${encodeURIComponent(path)}`}
            className="btn btn-sm"
          >
            History
          </Link>
          <MenuButton label="File actions" build={() => actions.menu([path])} />
        </div>
      </div>

      {isCadModel && !rawView ? (
        <ModelPage rev={activeRef} path={path} />
      ) : (
        <>
          {isLapSimAsset && TrackVehiclePreview && (
            <PluginBoundary name="track preview">
              <TrackVehiclePreview rev={activeRef} path={path} />
            </PluginBoundary>
          )}
          <section className="section-panel blob-panel">
            <FileTab
              key={path}
              client={client}
              repo={repo}
              theme={theme}
              rev={activeRef}
              path={path}
              comparison={{ base: defaultBase, head: activeRef || defaultHead }}
              status={status ?? undefined}
              version={version}
              session={session}
              mode={mode}
              role={role}
              refreshMetadata={refresh}
              openFile={(nextRev, nextPath) => void navigate(blobPath(repo, nextRev, nextPath))}
              onDirty={(changed) => setEditedPath(changed ? path : "")}
            />
          </section>
        </>
      )}
      {actions.dialog}
    </div>
  );
};
