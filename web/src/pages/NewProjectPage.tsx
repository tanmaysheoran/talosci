import React, { useRef, useState, type FormEvent } from "react";
import { Link, useNavigate } from "react-router";
import { dashboardPath, repoPath } from "../app/paths";
import { usePlugins } from "../app/PluginsContext";
import { useSession } from "../app/SessionContext";
import { Icon } from "../components/ui/Icon";
import type { ProjectTemplate } from "../core/api";
import { orderTemplates, templateLabel } from "../core/templates";
import { fromFileList, type StagedUploadFile } from "../core/dropFiles";
import { uploadFilesToRepo } from "../core/upload";

export const NewProjectPage: React.FC = () => {
  const { client, mode, refreshProjects } = useSession();
  const { installed, loading: pluginsLoading, templates: available } = usePlugins();
  const navigate = useNavigate();

  const [name, setName] = useState("");
  const [description, setDescription] = useState("");
  const [regulationProfile, setRegulationProfile] = useState("fsae-2026");
  const [templateChoice, setTemplate] = useState<ProjectTemplate | null>(null);
  const [initialFiles, setInitialFiles] = useState<StagedUploadFile[]>([]);
  const [localPath, setLocalPath] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const fileRef = useRef<HTMLInputElement>(null);
  const templates = orderTemplates(available);
  const template = templateChoice ?? templates[0] ?? "";
  const hasRegulations = installed.has("motorsport");

  async function handleSubmit(event: FormEvent) {
    event.preventDefault();
    if (busy) return;
    setBusy(true);
    setError("");
    try {
      if (mode === "local") {
        const project = await client.openProject(localPath.trim());
        refreshProjects();
        void navigate(repoPath(project.id));
        return;
      }
      if (!client.createProject) {
        throw new Error("Creating projects is not available in this mode.");
      }
      const project = await client.createProject(
        name.trim(),
        template || undefined,
        {
          description: description.trim() || undefined,
          regulationProfile: hasRegulations ? regulationProfile.trim() || undefined : undefined,
        },
      );
      if (initialFiles.length > 0) {
        const tree = await client.tree(project.id, "main");
        await uploadFilesToRepo(project.id, initialFiles, {
          branch: "main",
          parent: tree.rev,
          message: `Initial upload (${initialFiles.length} file${initialFiles.length === 1 ? "" : "s"})`,
          extractZip: true,
          stlAscii: "convert",
          stlUnits: "mm",
        });
      }
      refreshProjects();
      void navigate(repoPath(project.id));
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="page-container gh-page gh-page-narrow">
      <div className="gh-page-head">
        <div>
          <h1 className="gh-page-title">
            {mode === "local" ? "Open local repository" : "Create a new project"}
          </h1>
          <p className="gh-page-subtitle">
            {mode === "local"
              ? "Register an existing local TalosCI repository directory."
              : templates.length > 0
                ? "Start with a template or an empty project ready for your own files."
                : "Start with an empty project ready for your own files."}
          </p>
        </div>
      </div>

      <section className="section-panel account-form">
        <form className="account-form" onSubmit={(event) => void handleSubmit(event)}>
          {mode === "local" ? (
            <label className="form-field">
              <span>Repository path</span>
              <input
                type="text"
                value={localPath}
                onChange={(event) => setLocalPath(event.target.value)}
                placeholder="/path/to/my-wing"
                required
                disabled={busy}
                autoFocus
              />
            </label>
          ) : (
            <>
              <label className="form-field">
                <span>Project name</span>
                <input
                  type="text"
                  name="name"
                  value={name}
                  onChange={(event) => setName(event.target.value)}
                  placeholder="bracket-redesign"
                  pattern="[a-zA-Z0-9][a-zA-Z0-9_.\-]{0,63}"
                  title="Letters, digits, dots, underscores, or hyphens"
                  required
                  disabled={busy}
                  autoFocus
                />
              </label>

              <label className="form-field">
                <span>Description (optional)</span>
                <input
                  type="text"
                  name="description"
                  value={description}
                  onChange={(event) => setDescription(event.target.value)}
                  placeholder="Lighter mounting bracket with design checks"
                  maxLength={280}
                  disabled={busy}
                />
              </label>

              <label className="form-field">
                <span>Template</span>
                <select
                  name="template"
                  className="ref-select form-select"
                  value={template}
                  onChange={(event) => setTemplate(event.target.value)}
                  disabled={busy || pluginsLoading}
                >
                  {templates.map((slug) => (
                    <option key={slug} value={slug}>{templateLabel(slug)}</option>
                  ))}
                  <option value="">Empty project (upload your own files)</option>
                </select>
              </label>

              {hasRegulations && (
                <label className="form-field">
                  <span>Regulation profile</span>
                  <select
                    name="regulation_profile"
                    className="ref-select form-select"
                    value={regulationProfile}
                    onChange={(event) => setRegulationProfile(event.target.value)}
                    disabled={busy}
                  >
                    <option value="fsae-2026">fsae-2026</option>
                    <option value="f1-2026">f1-2026</option>
                    <option value="custom">custom</option>
                  </select>
                </label>
              )}

              <div className="form-field">
                <span>Initial files (optional — STL, YAML, or {installed.has("openfoam") && "OpenFOAM "}.zip)</span>
                <input
                  ref={fileRef}
                  type="file"
                  multiple
                  hidden
                  onChange={(e) => {
                    if (e.target.files) setInitialFiles(fromFileList(Array.from(e.target.files)));
                    e.target.value = "";
                  }}
                />
                <div className="inline-actions">
                  <button
                    type="button"
                    className="btn btn-sm"
                    disabled={busy}
                    onClick={() => fileRef.current?.click()}
                  >
                    <Icon name="upload" size={14} />
                    <span>Choose files…</span>
                  </button>
                  {initialFiles.length > 0 && (
                    <span className="muted mono">
                      {initialFiles.length} file{initialFiles.length === 1 ? "" : "s"} selected
                    </span>
                  )}
                </div>
              </div>
            </>
          )}

          {error && <p className="form-error" role="alert">{error}</p>}

          <div className="modal-actions">
            <Link to={dashboardPath()} className="btn">Cancel</Link>
            <button type="submit" className="btn btn-primary" disabled={busy || (mode !== "local" && pluginsLoading)}>
              {busy
                ? (mode === "local" ? "Opening…" : "Creating…")
                : (mode === "local" ? "Open repository" : "Create project")}
            </button>
          </div>
        </form>
      </section>
    </div>
  );
};
