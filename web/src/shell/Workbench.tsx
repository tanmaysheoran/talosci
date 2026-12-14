import React, { useCallback, useEffect, useRef, useState } from "react";
import type { DockviewApi } from "dockview";
import { Icon } from "../components/Icon";
import { useApiClient } from "../core/ApiContext";
import type { Session } from "../core/api";
import { formatRoute, parseRoute, tabId, useRoute, type TabLink } from "../core/router";
import { useResource } from "../core/useResource";
import { registry } from "../plugins";
import { ProjectSwitcher } from "./ProjectSwitcher";
import { Sidebar } from "./Sidebar";
import { isTool, placeTool, TabDock, type ToolPlacement } from "./TabDock";
import { WorkspaceEmpty } from "./WorkspaceEmpty";
import { WorkspaceTabs } from "./WorkspaceTabs";
import {
  loadSavedTheme,
  saveTheme,
  THEME_LIST,
  THEMES,
  type ThemeId,
} from "../themes";

function savedRoute(id: string) {
  try { return parseRoute(localStorage.getItem(`talos-route:${id}`) ?? ""); }
  catch { return parseRoute(""); }
}

function RevisionPicker({ label, value, options, disabled, onChange }: {
  label: "Base" | "Head";
  value: string;
  options: { value: string; label: string }[];
  disabled?: boolean;
  onChange: (value: string) => void;
}) {
  return <label className="ref-picker">
    <span className="ref-picker-label">{label}</span>
    <select className="ref-select" value={value} aria-label={`${label} revision`} title={value || undefined}
      disabled={disabled || !options.length} onChange={(event) => onChange(event.target.value)}>
      {!value && <option value="" disabled>{options.length ? "Select revision" : "No revisions"}</option>}
      {options.map((option) => <option key={option.value} value={option.value}>{option.label}</option>)}
    </select>
  </label>;
}

export const Workbench: React.FC<{ session?: Session; onLogout?: () => Promise<void> }> = ({ session, onLogout }) => {
  const client = useApiClient();
  const { route, navigate } = useRoute();
  const [revision, setRevision] = useState(0);
  const [projectVersion, setProjectVersion] = useState(0);
  const loadProjects = useCallback(() => client.projects(), [client, projectVersion]);
  const projects = useResource(loadProjects, "projects");
  const repo = route.repo || projects.data?.default || "";
  const defaultView = client.demoRefs ? "replay" : "diff";
  const tabs = registry.tabTypes().filter((tab) => tab.id !== "account" || session?.mode === "server");
  const linkedTabs = route.tabs.filter((tab) => tab.type === "file" || tab.type === "report" || tabs.some(({ id }) => id === tab.type));
  const openTabs = linkedTabs.length || route.active === "none" ? linkedTabs : [{ type: defaultView }];
  const active = openTabs.some((tab) => tabId(tab) === route.active) ? route.active : openTabs[0] ? tabId(openTabs[0]) : "";
  const [themeId, setThemeId] = useState<ThemeId>(() => loadSavedTheme());
  const [sessionError, setSessionError] = useState("");
  const [commandStatus, setCommandStatus] = useState("");
  const [sidebar, setSidebar] = useState({ repo: "", panel: "" });
  const [dock, setDock] = useState<{ repo: string; api: DockviewApi; placement: ToolPlacement }>();
  const [dirtyTabs, setDirtyTabs] = useState<Record<string, ReadonlySet<string>>>({});
  const [floatRequest, setFloatRequest] = useState<{ id: string; seq: number } | null>(null);
  const openTabsRef = useRef(openTabs);
  openTabsRef.current = openTabs;
  const reportLayout = useCallback((repo: string, api: DockviewApi, placement: ToolPlacement) => {
    setDock((previous) => previous?.api === api && previous.placement === placement ? previous : { repo, api, placement });
  }, []);
  const reportDirty = useCallback((repo: string, id: string, dirty: boolean) => {
    setDirtyTabs((previous) => {
      if (Boolean(previous[repo]?.has(id)) === dirty) return previous;
      const ids = new Set(previous[repo]);
      if (dirty) ids.add(id);
      else ids.delete(id);
      return { ...previous, [repo]: ids };
    });
  }, []);
  const dockApi = dock?.repo === repo ? dock.api : undefined;
  const projectAction = useRef<HTMLButtonElement>(null);
  const staticDemo = Boolean(client.demoRefs);
  const mode = projects.data?.mode ?? session?.mode;
  const loadStatus = useCallback(() => client.status(repo), [client, repo, revision]);
  const loadSnapshots = useCallback(() => client.snapshots(repo), [client, repo, revision]);
  const repoStatus = useResource(repo ? loadStatus : null, repo);
  const historyResource = useResource(repo ? loadSnapshots : null, repo);
  const status = repoStatus.data;
  const snapshots = historyResource.data;
  const canCreate = Boolean(session?.user.admin && client.createProject && mode !== "local");
  const activeTheme = THEMES[themeId];
  const error = sessionError || projects.error || repoStatus.error || historyResource.error;
  const refreshMetadata = useCallback(() => setRevision((n) => n + 1), []);

  const branches = status?.branches ?? [];
  const history = snapshots?.snapshots ?? [];
  const main = branches.find((branch) => branch.name === "main")?.name;
  const current = branches.find((branch) => branch.name === status?.status.branch)?.name ?? branches[0]?.name;
  const other = branches.find((branch) => branch.name !== main)?.name;
  const latest = history[0]?.id;
  const defaultBase = main && other ? main : history[1]?.id ?? latest;
  const comparisonBranch = main && other ? (current !== main ? current : other) : current;
  const defaultHead = mode === "local" && !(main && other) ? latest : comparisonBranch ?? latest;
  const baseRef = client.demoRefs?.base ?? (route.base || defaultBase || "");
  const headRef = client.demoRefs?.head ?? (route.head || defaultHead || "");
  const setRefs = (base: string, head: string) => navigate({ ...route, repo, base, head });
  const setProject = (id: string) => {
    if (id === repo || (dirtyTabs[repo]?.size && !window.confirm("Discard unsaved changes?"))) return;
    navigate({ ...savedRoute(id), repo: id });
  };
  const selectTab = (tab: TabLink, base = route.base, head = route.head) => {
    const active = tabId(tab);
    const next = openTabs.some((item) => tabId(item) === active) ? openTabs : [...openTabs, tab];
    navigate({ repo, base, head, active, tabs: next });
  };
  const selectSidebar = (panel: string) => setSidebar({ repo, panel });
  const openFile = (rev: string, path: string) => selectTab({ type: "file", rev, path });
  const floatReport = (format: "markdown" | "fsae_design") => {
    const tab: TabLink = { type: "report", rev: format };
    const id = tabId(tab);
    const next = openTabsRef.current.filter((item) => item.type !== "report");
    next.push(tab);
    navigate({ repo, base: route.base, head: route.head, active: id, tabs: next });
    setFloatRequest((prev) => ({ id, seq: (prev?.seq ?? 0) + 1 }));
  };
  const host = {
    client, repo, resource: { type: active }, comparison: { base: baseRef, head: headRef },
    theme: activeTheme, refreshMetadata, session, mode, status: status ?? undefined, version: revision,
    selectHead: (head: string) => setRefs(baseRef || head, head),
    replaceRef: (ref: string, replacement: string) =>
      setRefs(baseRef === ref ? replacement : baseRef, headRef === ref ? replacement : headRef),
    openFiles: () => selectSidebar("files"),
    openFile,
    floatReport,
    role: projects.data?.projects.find((project) => project.id === repo)?.role,
    selectComparison: (base: string, head: string) => selectTab({ type: "diff" }, base, head),
  };

  useEffect(() => {
    if (!route.repo) return;
    try { localStorage.setItem(`talos-route:${route.repo}`, formatRoute(route)); } catch { /* optional storage */ }
  }, [route]);

  useEffect(() => {
    if (!repo || route.repo) return;
    const saved = savedRoute(repo);
    if (saved.repo && !route.tabs.length && !route.base && !route.head) {
      navigate({ ...saved, repo }, true);
    } else {
      navigate({ ...route, repo, tabs: openTabs, active }, true);
    }
  }, [repo, route, openTabs, active, navigate]);

  useEffect(() => {
    document.documentElement.dataset.theme = themeId;
    saveTheme(themeId);
    const metaTheme = document.querySelector('meta[name="theme-color"]');
    if (metaTheme) {
      metaTheme.setAttribute("content", getComputedStyle(document.documentElement).getPropertyValue("--bg-surface").trim());
    }
  }, [themeId, activeTheme.isLight]);

  const refOptions = [
    ...(status?.branches.map((b) => ({
      value: b.name,
      label: b.name,
    })) ?? []),
    ...(snapshots?.snapshots.slice(0, 12).map((s) => ({
      value: s.id,
      label: `${s.id.slice(0, 8)} · ${s.message.slice(0, 20)}`,
    })) ?? []),
  ];

  for (const ref of new Set([baseRef, headRef].filter(Boolean))) {
    if (!refOptions.some((option) => option.value === ref)) refOptions.push({ value: ref, label: ref });
  }
  const projectName = projects.data?.projects.find((project) => project.id === repo)?.name ?? repo;

  return (
    <div className="app-shell">
      <div className={`top-progress-track ${repoStatus.loading || historyResource.loading || projects.loading ? "is-active" : ""}`} aria-hidden="true">
        <div className="top-progress-bar" />
      </div>

      <header className="topbar">
        <div className="topbar-project-row">
          <div className="brand-group">
            <span className="brand-logo">
              <span className="brand-mark" title="TalosCI">
                <svg width="18" height="18" viewBox="0 0 20 20" fill="none" aria-hidden="true">
                  <path d="M2.5 13.5C6.5 13.2 12.2 11.4 17.5 6.8C13.8 8.3 8.5 9.2 2.5 9.6V13.5Z" fill="currentColor" />
                  <path d="M4.5 7.2C8.2 6.9 12.8 5.6 17.5 2.5C14.3 3.4 9.5 4.1 4.5 4.4V7.2Z"
                    fill="currentColor" fillOpacity="0.48" />
                </svg>
              </span>
              <span className="brand-wordmark">TalosCI</span>
            </span>
            {projects.data && <>
              <span className="brand-sep" aria-hidden="true" />
              <ProjectSwitcher client={client} data={projects.data} selected={repo} onSelect={setProject}
                onOpen={(id) => { setProjectVersion((value) => value + 1); setProject(id); }}
                canCreate={canCreate} actionRef={projectAction} />
            </>}
            {staticDemo && <span className="reg-tag">Demo</span>}
          </div>
          <div className="workspace-preferences">
            <div className="theme-picker" title="Workspace theme">
              <Icon name={activeTheme.isLight ? "sun" : "moon"} size={15} />
              <select className="theme-select" value={themeId} aria-label="Color theme"
                onChange={(event) => setThemeId(event.target.value as ThemeId)}>
                {THEME_LIST.map(({ id, label }) => <option key={id} value={id}>{label}</option>)}
              </select>
            </div>
            {session?.mode === "server" && <button type="button" className="btn" title={session.user.username}
              onClick={() => void onLogout?.().catch((error: Error) => setSessionError(error.message))}>Sign out</button>}
          </div>
        </div>

        <div className="topbar-view-row">
          <WorkspaceTabs tabs={openTabs.filter((tab) => (tab.type === "file" || tab.type === "report") && repo)} active={active} dirty={dirtyTabs[repo]}
            views={tabs.filter(({ id }) => repo || id === "account")} onSelect={selectTab}
            placement={dockApi && openTabs.some((tab) => tabId(tab) === active && isTool(tab.type)) ? dock?.placement : undefined}
            onPlace={(action) => { if (dockApi) placeTool(dockApi, active, action); }}
            onClose={(id) => dockApi?.getPanel(id)?.api.close()} />

          <div className="revision-toolbar" role="group" aria-label="Comparison revisions">
            <RevisionPicker label="Base" value={baseRef} options={refOptions} disabled={staticDemo}
              onChange={(base) => setRefs(base, headRef)} />
            <button
              type="button"
              className="btn btn-icon swap-refs"
              onClick={() => setRefs(headRef, baseRef)}
              disabled={staticDemo || !baseRef || !headRef || baseRef === headRef}
              title="Swap base and head"
              aria-label="Swap base and head"
            >
              <Icon name="swap" size={16} />
            </button>
            <RevisionPicker label="Head" value={headRef} options={refOptions} disabled={staticDemo}
              onChange={(head) => setRefs(baseRef, head)} />
          </div>
        </div>
      </header>

      <main className="workbench-main">
        {error && (
          <div className="workspace-error" role="alert">
            {error}
          </div>
        )}

        {(repo || active === "account") && (
          <div className="workbench-body" key={repo}>
            {!staticDemo && repo && <Sidebar {...host} openFile={openFile}
              activeFile={openTabs.find((tab) => tab.type === "file" && tabId(tab) === active)}
              panel={sidebar.repo === repo ? sidebar.panel : ""} onSelect={selectSidebar} />}
            <div className={`workbench-dock${openTabs.length ? "" : " is-empty"}`}>
              <TabDock host={host} tabs={openTabs} active={active} dirty={dirtyTabs[repo]} floatRequest={floatRequest}
                onDirty={reportDirty} onLayout={reportLayout}
                onChange={(items, selected) => navigate({ ...route, repo, tabs: items, active: selected || "none" }, true)} />
              {!openTabs.length && <WorkspaceEmpty icon="file" title="No open tabs">
                Select a workspace tab or open a file from the sidebar.
              </WorkspaceEmpty>}
            </div>
          </div>
        )}
        {!repo && active !== "account" && !projects.loading && !error &&
          <WorkspaceEmpty icon="folder" title="No project selected"
            action={(canCreate || mode === "local") && <button className="btn btn-primary" type="button"
              onClick={() => projectAction.current?.click()}>
              <Icon name={canCreate ? "plus" : "folder"} size={15} />{canCreate ? "Create a project" : "Open a repository"}
            </button>}>
            {mode === "standalone" ? "Create a project from scratch or start with a rear wing example." : "Select a repository to inspect its files and snapshots."}
          </WorkspaceEmpty>}
      </main>
      {repo && <footer className="workbench-status">
        <div className="status-project">
          <span title={projectName}>{projectName}</span>
          <span className="status-head mono" title={headRef}><Icon name={branches.some(({ name }) => name === headRef) ? "branch" : "file"} size={13} />
            {headRef ? `Head: ${headRef}` : "No revisions"}
          </span>
          {status?.pipeline?.project?.regulation_profile && (
            <span className="status-regulation">{status.pipeline.project.regulation_profile}</span>
          )}
        </div>
        {commandStatus && <span className="command-result" role="status">{commandStatus}</span>}
        {registry.listCommands().map((command) => <button type="button" className="status-command" key={command.id}
          onClick={async () => {
            try {
              await command.run(host);
              setCommandStatus("Workspace link copied");
            } catch (error) {
              setCommandStatus(error instanceof Error ? error.message : String(error));
            }
          }} title={command.title} aria-label={command.title}><Icon name="link" size={14} /><span>Copy link</span></button>)}
      </footer>}
    </div>
  );
};
