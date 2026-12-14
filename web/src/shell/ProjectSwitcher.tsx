import { useState, type FormEvent, type RefObject } from "react";
import { Icon } from "../components/Icon";
import type { ApiClient, ProjectList, ProjectTemplate } from "../core/api";

interface Props {
  client: ApiClient;
  data: ProjectList;
  selected: string;
  onSelect: (id: string) => void;
  onOpen: (id: string) => void;
  canCreate?: boolean;
  actionRef: RefObject<HTMLButtonElement | null>;
}

export function ProjectSwitcher({ client, data, selected, onSelect, onOpen, canCreate, actionRef }: Props) {
  const [opening, setOpening] = useState(false);
  const [path, setPath] = useState("");
  const [template, setTemplate] = useState<ProjectTemplate | "">("");
  const [pending, setPending] = useState(false);
  const [error, setError] = useState("");
  const local = data.mode === "local";

  function close() {
    setOpening(false);
    setError("");
    actionRef.current?.focus();
  }

  async function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (pending || !path.trim() || (!local && !client.createProject)) return;
    setPending(true);
    setError("");
    try {
      const project = local ? await client.openProject(path.trim()) : await client.createProject!(path.trim(), template || undefined);
      close();
      setPath("");
      setTemplate("");
      onOpen(project.id);
    } catch (error) {
      setError(error instanceof Error ? error.message : String(error));
    } finally {
      setPending(false);
    }
  }

  if (data.mode === "demo") return <span className="brand-repo">{data.projects[0]?.name}</span>;
  return (
    <div className="project-switcher">
      <div className="project-select">
        <Icon name="folder" size={15} />
        <select className="ref-select" value={selected} aria-label="Project" disabled={!data.projects.length} title={selected || "No project"}
          onChange={(e) => onSelect(e.target.value)}>
          {!data.projects.some((project) => project.id === selected) && <option value={selected} disabled>{selected || "No project"}</option>}
          {data.projects.map((project) => <option key={project.id} value={project.id} title={project.path}>{project.name}</option>)}
        </select>
      </div>
      {(local || (canCreate && client.createProject)) && (
        <button ref={actionRef} type="button" className="btn project-trigger" aria-expanded={opening} disabled={pending}
          onClick={() => opening ? close() : setOpening(true)}>
          <Icon name={local ? "folder" : "plus"} size={14} />{local ? "Open project" : "New project"}
        </button>
      )}
      {opening && (
        <form className="project-open-form section-panel" onSubmit={submit} onKeyDown={(event) => {
          if (event.key === "Escape" && !pending) close();
        }}>
          <h2>{local ? "Open project" : "Create project"}</h2>
          <label htmlFor="project-path">{local ? "Repository path" : "Project name"}</label>
          <input id="project-path" value={path} onChange={(event) => setPath(event.target.value)}
            placeholder={local ? "/path/to/repository" : "rear-wing-study"} autoFocus required disabled={pending}
            autoCapitalize="none" autoCorrect="off" spellCheck={false} />
          {data.mode === "standalone" && <>
            <label htmlFor="project-template">Starter</label>
            <select id="project-template" className="ref-select" value={template} disabled={pending}
              onChange={(event) => setTemplate(event.target.value as ProjectTemplate | "")}>
              <option value="">Empty project</option>
              <option value="fsae-rear-wing">Formula SAE rear wing</option>
              <option value="f1-rear-wing">Formula 1 rear wing</option>
            </select>
          </>}
          <div className="project-form-actions">
            <button type="button" className="btn" disabled={pending} onClick={close}>Cancel</button>
            <button type="submit" className="btn btn-primary" disabled={pending || !path.trim()}>{pending ? "Saving…" : local ? "Open" : "Create"}</button>
          </div>
          {error && <span role="alert">{error}</span>}
        </form>
      )}
    </div>
  );
}
