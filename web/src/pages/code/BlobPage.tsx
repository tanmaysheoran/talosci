import React, { useMemo, useState } from "react";
import { Link, useNavigate, useParams } from "react-router";
import { blobPath, commitsPath, splitRefPath, treePath } from "../../app/paths";
import { usePlugin } from "../../app/PluginsContext";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { useTheme } from "../../app/ThemeContext";
import { Icon } from "../../components/ui/Icon";
import { PluginBoundary } from "../../components/ui/PluginBoundary";
import { usesFormatPreview } from "../../core/formatPreview";
import { pathBreadcrumbs } from "../../core/tree";
import { FileTab } from "../../viewers/files/FileTab";
import { ModelPage } from "./ModelPage";

export const BlobPage: React.FC = () => {
  const { client, session, mode } = useSession();
  const { repo, status, branchNames, defaultBranch, defaultBase, defaultHead, role, version, refresh } = useRepo();
  const { theme } = useTheme();
  const { TrackVehiclePreview } = usePlugin("lapsim");
  const navigate = useNavigate();
  const params = useParams();
  const [, setDirty] = useState(false);
  const [rawView, setRawView] = useState(false);

  const splat = params["*"] ?? "";
  const { ref, path } = useMemo(
    () => splitRefPath(splat, branchNames),
    [splat, branchNames],
  );
  const activeRef = ref || defaultBranch || "HEAD";
  const crumbs = pathBreadcrumbs(path);
  const lowerPath = path.toLowerCase();
  const isCadModel =
    lowerPath.endsWith(".stl") ||
    lowerPath.endsWith(".step") ||
    lowerPath.endsWith(".stp") ||
    lowerPath.endsWith(".iges") ||
    lowerPath.endsWith(".igs");
  const downloadHref = client.fileUrl ? client.fileUrl(repo, activeRef, path) : undefined;

  const isLapSimAsset =
    lowerPath.endsWith("vehicle.yaml") ||
    lowerPath.endsWith("vehicle.yml") ||
    /^tracks\/.+\.(json|yaml|yml|csv|gpx)$/i.test(path);

  return (
    <div className="page-container gh-page">
      <div className="blob-header">
        <nav className="breadcrumbs" aria-label="File path">
          <Link to={treePath(repo, activeRef)} className="crumb-link mono">
            {repo}
          </Link>
          {crumbs.map((crumb, idx) => (
            <React.Fragment key={crumb.path}>
              <span className="crumb-sep" aria-hidden="true">/</span>
              {idx === crumbs.length - 1 ? (
                <span className="crumb-current mono">{crumb.name}</span>
              ) : (
                <Link to={treePath(repo, activeRef, crumb.path)} className="crumb-link mono">
                  {crumb.name}
                </Link>
              )}
            </React.Fragment>
          ))}
        </nav>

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
            <a href={downloadHref} download={crumbs[crumbs.length - 1]?.name} className="btn btn-sm">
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
              onDirty={setDirty}
            />
          </section>
        </>
      )}
    </div>
  );
};
