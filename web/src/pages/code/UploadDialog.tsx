import React, { useEffect, useMemo, useRef, useState, type FormEvent } from "react";
import { Dialog } from "../../components/ui/Dialog";
import { Icon } from "../../components/ui/Icon";
import type { ApiClient } from "../../core/api";
import { ShareOffset } from "../../components/ui/Timestamp";
import { fromFileList, type StagedUploadFile } from "../../core/dropFiles";
import {
  UploadError,
  uploadFilesToRepo,
  type UploadProgress,
  type UploadResponse,
} from "../../core/upload";

export interface UploadDialogProps {
  open: boolean;
  repo: string;
  branch: string;
  parent: string | null;
  targetDir: string;
  existingPaths: ReadonlySet<string>;
  initialFiles?: StagedUploadFile[];
  client: ApiClient;
  onClose: () => void;
  onUploaded: (response: UploadResponse) => void;
}

function joinPath(dir: string, rel: string): string {
  const cleanDir = dir.replace(/^\/+|\/+$/g, "");
  const cleanRel = rel.replace(/^\/+/, "");
  return cleanDir ? `${cleanDir}/${cleanRel}` : cleanRel;
}

function fmtSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${(bytes / 1024).toFixed(1)} KB`;
  return `${(bytes / (1024 * 1024)).toFixed(2)} MB`;
}

export const UploadDialog: React.FC<UploadDialogProps> = ({
  open,
  repo,
  branch,
  parent,
  targetDir: initialTargetDir,
  existingPaths,
  initialFiles,
  client,
  onClose,
  onUploaded,
}) => {
  const [files, setFiles] = useState<StagedUploadFile[]>([]);
  const [targetDir, setTargetDir] = useState(initialTargetDir);
  const [message, setMessage] = useState("");
  const [replace, setReplace] = useState(false);
  const [extractZip, setExtractZip] = useState(true);
  const [stlAscii, setStlAscii] = useState<"convert" | "keep">("convert");
  const [stlUnits, setStlUnits] = useState<"mm" | "cm" | "m" | "in">("mm");
  const [progress, setProgress] = useState<UploadProgress | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [serverConflicts, setServerConflicts] = useState<string[]>([]);
  const [staleParent, setStaleParent] = useState(false);
  const abortRef = useRef<AbortController | null>(null);
  const fileInputRef = useRef<HTMLInputElement>(null);
  const folderInputRef = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (open) {
      setFiles(initialFiles ?? []);
      setTargetDir(initialTargetDir);
      setMessage(
        initialFiles && initialFiles.length === 1
          ? `Upload ${initialFiles[0].path}`
          : initialFiles && initialFiles.length > 1
            ? `Upload ${initialFiles.length} files`
            : "",
      );
      setReplace(false);
      setExtractZip(true);
      setStlAscii("convert");
      setStlUnits("mm");
      setProgress(null);
      setError("");
      setServerConflicts([]);
      setStaleParent(false);
    } else {
      abortRef.current?.abort();
    }
  }, [open, initialFiles, initialTargetDir]);

  const hasStl = useMemo(
    () => files.some((f) => f.path.toLowerCase().endsWith(".stl") || f.path.toLowerCase().endsWith(".zip")),
    [files],
  );
  const hasZip = useMemo(
    () => files.some((f) => f.path.toLowerCase().endsWith(".zip")),
    [files],
  );
  const localConflicts = useMemo(() => {
    if (replace) return [];
    const list: string[] = [];
    for (const item of files) {
      if (extractZip && item.path.toLowerCase().endsWith(".zip")) continue;
      const full = joinPath(targetDir, item.path);
      if (existingPaths.has(full)) list.push(full);
    }
    return list;
  }, [files, targetDir, existingPaths, replace, extractZip]);

  const totalBytes = useMemo(
    () => files.reduce((sum, item) => sum + item.file.size, 0),
    [files],
  );

  function addPickedFiles(picked: StagedUploadFile[]) {
    if (picked.length === 0) return;
    setFiles((prev) => {
      const byPath = new Map(prev.map((item) => [item.path, item]));
      for (const item of picked) byPath.set(item.path, item);
      const next = [...byPath.values()];
      if (!message) {
        setMessage(next.length === 1 ? `Upload ${next[0].path}` : `Upload ${next.length} files`);
      }
      return next;
    });
    setError("");
    setServerConflicts([]);
  }

  async function runUpload(opts?: { forceReplace?: boolean; overrideParent?: string | null }) {
    if (busy || files.length === 0) return;
    const controller = new AbortController();
    abortRef.current = controller;
    setBusy(true);
    setError("");
    setServerConflicts([]);
    setStaleParent(false);
    setProgress({ phase: "uploading", percent: 0, loaded: 0, total: totalBytes });

    try {
      const response = await uploadFilesToRepo(repo, files, {
        branch,
        parent: opts?.overrideParent !== undefined ? opts.overrideParent : parent,
        message: message.trim() || `Upload ${files.length} file(s)`,
        targetDir: targetDir.trim(),
        replace: opts?.forceReplace ?? replace,
        extractZip: hasZip && extractZip,
        stlAscii,
        stlUnits,
        onProgress: setProgress,
        signal: controller.signal,
      });
      onUploaded(response);
      onClose();
    } catch (err) {
      if (err instanceof UploadError) {
        setError(err.message);
        if (err.status === 409) {
          if (err.conflicts.length > 0) {
            setServerConflicts(err.conflicts);
          } else {
            setStaleParent(true);
          }
        }
      } else {
        setError(err instanceof Error ? err.message : String(err));
      }
    } finally {
      setBusy(false);
    }
  }

  async function retryOnLatest() {
    if (busy) return;
    try {
      const status = await client.status(repo);
      const latestTip = status.branches.find((b) => b.name === branch)?.target ?? null;
      await runUpload({ overrideParent: latestTip });
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    }
  }

  function handleSubmit(event: FormEvent) {
    event.preventDefault();
    void runUpload();
  }

  const shownConflicts = serverConflicts.length > 0 ? serverConflicts : localConflicts;

  return (
    <Dialog
      open={open}
      title="Upload files"
      description={`Commit files, folders, STL models, or .zip archives to ${branch}.`}
      onClose={() => {
        abortRef.current?.abort();
        onClose();
      }}
      wide
    >
      <form className="account-form" onSubmit={handleSubmit}>
        <div className="upload-pickers">
          <input
            ref={fileInputRef}
            type="file"
            multiple
            hidden
            onChange={(e) => {
              if (e.target.files) addPickedFiles(fromFileList(Array.from(e.target.files)));
              e.target.value = "";
            }}
          />
          <input
            ref={folderInputRef}
            type="file"
            multiple
            hidden
            {...({ webkitdirectory: "", directory: "" } as Record<string, string>)}
            onChange={(e) => {
              if (e.target.files) addPickedFiles(fromFileList(Array.from(e.target.files)));
              e.target.value = "";
            }}
          />
          <button
            type="button"
            className="btn btn-sm"
            disabled={busy}
            onClick={() => fileInputRef.current?.click()}
          >
            <Icon name="upload" size={14} />
            <span>Choose files</span>
          </button>
          <button
            type="button"
            className="btn btn-sm"
            disabled={busy}
            onClick={() => folderInputRef.current?.click()}
          >
            <Icon name="folder" size={14} />
            <span>Choose folder</span>
          </button>
          {files.length > 0 && (
            <span className="muted mono upload-summary">
              {files.length} file{files.length === 1 ? "" : "s"} · {fmtSize(totalBytes)}
            </span>
          )}
        </div>

        {files.length > 0 && (
          <div className="upload-file-list">
            {files.slice(0, 40).map((item) => {
              const full = joinPath(targetDir, item.path);
              const isConflict = !replace && existingPaths.has(full);
              return (
                <div key={item.path} className="upload-file-row">
                  <span className="mono upload-file-path" title={full}>
                    {full}
                    {isConflict && <span className="pill run-state-pill state-warn">exists</span>}
                  </span>
                  <span className="muted mono">{fmtSize(item.file.size)}</span>
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={busy}
                    aria-label={`Remove ${item.path}`}
                    onClick={() => setFiles((prev) => prev.filter((f) => f.path !== item.path))}
                  >
                    ×
                  </button>
                </div>
              );
            })}
            {files.length > 40 && (
              <div className="muted upload-file-more">
                …and {files.length - 40} more files
              </div>
            )}
          </div>
        )}

        <label className="form-field">
          <span>Target directory (optional)</span>
          <input
            type="text"
            value={targetDir}
            placeholder="cad"
            disabled={busy}
            onChange={(e) => setTargetDir(e.target.value)}
          />
        </label>

        {hasZip && (
          <label className="form-checkbox">
            <input
              type="checkbox"
              checked={extractZip}
              disabled={busy}
              onChange={(e) => setExtractZip(e.target.checked)}
            />
            <span>Extract .zip archives into the repository</span>
          </label>
        )}

        {hasStl && (
          <div className="upload-stl-options">
            <label className="form-field">
              <span>STL units</span>
              <select
                className="ref-select form-select"
                value={stlUnits}
                disabled={busy}
                onChange={(e) => setStlUnits(e.target.value as "mm" | "cm" | "m" | "in")}
              >
                <option value="mm">Millimeters (mm — Talos default)</option>
                <option value="m">Meters (m → scale ×1000 to mm)</option>
                <option value="cm">Centimeters (cm → scale ×10 to mm)</option>
                <option value="in">Inches (in → scale ×25.4 to mm)</option>
              </select>
            </label>
            <label className="form-field">
              <span>ASCII STL handling</span>
              <select
                className="ref-select form-select"
                value={stlAscii}
                disabled={busy}
                onChange={(e) => setStlAscii(e.target.value as "convert" | "keep")}
              >
                <option value="convert">Convert ASCII STL to binary (enables mesh analysis &amp; 3D codec)</option>
                <option value="keep">Keep ASCII STL as-is</option>
              </select>
            </label>
          </div>
        )}

        <label className="form-checkbox">
          <input
            type="checkbox"
            checked={replace}
            disabled={busy}
            onChange={(e) => setReplace(e.target.checked)}
          />
          <span>Replace existing files at the same paths</span>
        </label>
        <ShareOffset disabled={busy} />

        <label className="form-field">
          <span>Commit message</span>
          <input
            type="text"
            value={message}
            onChange={(e) => setMessage(e.target.value)}
            placeholder="Upload files"
            required
            maxLength={4096}
            disabled={busy}
          />
        </label>

        {shownConflicts.length > 0 && (
          <div className="upload-warning" role="alert">
            <strong>{shownConflicts.length} path(s) already exist:</strong>{" "}
            <span className="mono">{shownConflicts.slice(0, 5).join(", ")}</span>
            {shownConflicts.length > 5 && ` (+${shownConflicts.length - 5} more)`}
          </div>
        )}

        {progress && busy && (
          <div className="upload-progress" role="status">
            <div className="upload-progress-label">
              {progress.phase === "processing"
                ? "Processing and committing…"
                : `Uploading ${progress.percent}%`}
            </div>
            <progress
              className="upload-progress-bar"
              value={Math.max(progress.percent, 4)}
              max={100}
            />
          </div>
        )}

        {error && <p className="form-error" role="alert">{error}</p>}

        <div className="modal-actions">
          {serverConflicts.length > 0 && !busy && (
            <button
              type="button"
              className="btn"
              onClick={() => {
                setReplace(true);
                void runUpload({ forceReplace: true });
              }}
            >
              Replace and retry
            </button>
          )}
          {staleParent && !busy && (
            <button
              type="button"
              className="btn"
              onClick={() => void retryOnLatest()}
            >
              Retry on latest
            </button>
          )}
          <button
            type="button"
            className="btn"
            onClick={() => {
              abortRef.current?.abort();
              onClose();
            }}
          >
            Cancel
          </button>
          <button
            type="submit"
            className="btn btn-primary"
            disabled={busy || files.length === 0 || !message.trim()}
          >
            {busy ? "Uploading…" : "Commit upload"}
          </button>
        </div>
      </form>
    </Dialog>
  );
};
