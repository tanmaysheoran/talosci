import { createContext, useContext, useEffect, useRef, useState } from "react";
import {
  DockviewReact,
  type DockviewApi,
  type IDockviewHeaderActionsProps,
  type IDockviewPanelHeaderProps,
  type IDockviewPanelProps,
} from "dockview";
import "dockview/dist/styles/dockview.css";
import { Icon } from "../components/Icon";
import { ReportViewer } from "../components/ReportModal";
import type { TabProps } from "../core/registry";
import { tabId, type TabLink } from "../core/router";
import { registry } from "../plugins";
import { FileTab } from "../viewers/files/FileTab";

const HostContext = createContext<{
  host: TabProps;
  dirty?: ReadonlySet<string>;
  onDirty: (repo: string, id: string, dirty: boolean) => void;
} | null>(null);

function Panel({ params, api }: IDockviewPanelProps<TabLink>) {
  const { host, onDirty } = useContext(HostContext)!;
  const { repo } = host;
  useEffect(() => () => {
    if (params.type === "file") onDirty(repo, api.id, false);
  }, [onDirty, repo, api.id, params.type]);
  if (params.type === "account" && host.mode !== "server") return null;
  if (params.type === "file" && params.rev && params.path) {
    return <div className="workbench-panel"><FileTab {...host} rev={params.rev} path={params.path}
      onDirty={(dirty) => onDirty(repo, api.id, dirty)} /></div>;
  }
  if (params.type === "report") {
    return (
      <div className="workbench-panel report-panel">
        <ReportViewer
          client={host.client}
          repo={repo}
          baseRef={host.comparison.base}
          headRef={host.comparison.head}
          initialFormat={params.rev === "fsae_design" ? "fsae_design" : "markdown"}
        />
      </div>
    );
  }
  const Component = registry.getTabType(params.type)?.component;
  return Component ? <div className="workbench-panel"><Component {...host} resource={params} /></div> : null;
}

const components = { tab: Panel };

export type ToolPlacement = "tab" | "floating" | "docked";
export type PlacementAction = "tab" | "floating" | "left" | "right" | "bottom";
type SnapEdge = "left" | "right" | "bottom";

export function isTool(type: string) {
  return type === "file" || type === "replay" || type === "report";
}

function panelTitle(tab: TabLink) {
  if (tab.type === "report") return "Review report";
  return tab.path?.split("/").pop() ?? registry.getTabType(tab.type)?.title ?? tab.type;
}

function primaryGroup(api: DockviewApi) {
  const grid = api.groups.filter((group) => group.api.location.type === "grid");
  return grid.find((group) => group.panels.some((p) => !isTool(p.params?.type))) ?? grid[0];
}

function addTab(api: DockviewApi, tab: TabLink, inactive = false) {
  const group = primaryGroup(api);
  return api.addPanel({
    id: tabId(tab), component: "tab", params: tab, inactive, renderer: "always",
    title: panelTitle(tab),
    position: group ? { referenceGroup: group } : undefined,
  });
}

export function placeTool(api: DockviewApi, id: string, action: PlacementAction) {
  const panel = api.getPanel(id);
  if (!panel || !isTool(panel.params?.type)) return;
  if (action === "floating" && panel.group.api.location.type === "floating") {
    panel.api.setActive();
    return;
  }
  // A file deep link, report, or the demo replay can be the only open view. Leave a review underneath it.
  if (!api.panels.some((p) => !isTool(p.params?.type))) addTab(api, { type: "diff" }, true);
  const group = primaryGroup(api)!;
  if (action === "floating") {
    api.addFloatingGroup(panel, {
      position: { right: 12, top: 12 },
      width: Math.max(300, Math.min(640, api.width - 24)),
      height: Math.max(260, Math.min(540, api.height - 24)),
    });
    panel.api.setActive();
  } else {
    panel.api.moveTo({ group, position: action === "tab" ? "center" : action });
    panel.api.setActive();
  }
}

function ToolTitle({ api }: IDockviewPanelHeaderProps) {
  return (
    <span className="tool-title" title="Drag to magnetically dock onto the grid">
      <Icon name="grip" size={13} />
      <span>{api.title}</span>
    </span>
  );
}

function ToolHeaderActions({ api, containerApi, activePanel }: IDockviewHeaderActionsProps) {
  const hostState = useContext(HostContext);
  const id = activePanel?.id;
  const type = activePanel?.params?.type;
  if (!id || !type || !isTool(type)) return null;
  const isFloating = api.location.type === "floating";
  const closable = type === "file" || type === "report";
  return (
    <div className="tool-header-actions">
      {isFloating ? (
        <>
          <button type="button" className="dock-action" title="Dock right" aria-label="Dock right"
            onClick={() => placeTool(containerApi, id, "right")}>
            <Icon name="split-right" size={14} />
          </button>
          <button type="button" className="dock-action" title="Dock below" aria-label="Dock below"
            onClick={() => placeTool(containerApi, id, "bottom")}>
            <Icon name="split-below" size={14} />
          </button>
        </>
      ) : (
        <button type="button" className="dock-action" title="Float panel" aria-label="Float panel"
          onClick={() => placeTool(containerApi, id, "floating")}>
          <Icon name="float" size={14} />
        </button>
      )}
      <button type="button" className="dock-action" title="Return to tabs" aria-label="Return to tabs"
        onClick={() => placeTool(containerApi, id, "tab")}>
        <Icon name="dock-tab" size={14} />
      </button>
      {closable && (
        <button type="button" className="dock-action" title={`Close ${activePanel.title ?? "panel"}`}
          aria-label={`Close ${activePanel.title ?? "panel"}`}
          onClick={() => {
            if (hostState?.dirty?.has(id) && !window.confirm("Discard unsaved changes?")) return;
            activePanel.api.close();
          }}>
          <Icon name="close" size={13} />
        </button>
      )}
    </div>
  );
}

function applyTabs(api: DockviewApi, tabs: TabLink[], active: string) {
  const ids = new Set(tabs.map(tabId));
  for (const panel of api.panels) {
    if (!ids.has(panel.id)) api.removePanel(panel);
  }
  for (const tab of tabs) {
    const id = tabId(tab);
    const existing = api.getPanel(id);
    if (!existing) addTab(api, tab);
    else if (tab.type === "report" && existing.params?.rev !== tab.rev) {
      existing.api.updateParameters(tab);
    }
  }
  const selected = api.getPanel(active);
  if (selected && selected.id !== api.activePanel?.id) selected.api.setActive();
}

interface Props {
  host: TabProps;
  tabs: TabLink[];
  active: string;
  dirty?: ReadonlySet<string>;
  floatRequest?: { id: string; seq: number } | null;
  onChange: (tabs: TabLink[], active: string) => void;
  onLayout: (repo: string, api: DockviewApi, placement: ToolPlacement) => void;
  onDirty: (repo: string, id: string, dirty: boolean) => void;
}

export function TabDock({ host, tabs, active, dirty, floatRequest, onChange, onLayout, onDirty }: Props) {
  const [api, setApi] = useState<DockviewApi>();
  const [snapEdge, setSnapEdge] = useState<SnapEdge | null>(null);
  const stageRef = useRef<HTMLDivElement>(null);
  const handledFloatSeq = useRef(0);
  const inputs = useRef({ tabs, active, onChange });
  inputs.current = { tabs, active, onChange };
  const cacheKey = `talos-dock:${host.repo}`;

  useEffect(() => {
    if (!api) return;
    try {
      const layout = localStorage.getItem(cacheKey);
      if (layout) {
        api.fromJSON(JSON.parse(layout));
        for (const panel of api.panels) {
          if (panel.title?.startsWith("● ")) panel.api.setTitle(panel.title.slice(2));
        }
      }
    } catch {
      // Layouts from older versions can be rebuilt from the open tabs.
      api.clear();
    }
    applyTabs(api, inputs.current.tabs, inputs.current.active);
    // Older layouts allowed the main navigation views to live in separate windows.
    const main = primaryGroup(api);
    for (const panel of api.panels) {
      if (main && panel.group !== main && !isTool(panel.params?.type)) panel.api.moveTo({ group: main });
    }
    api.getPanel(inputs.current.active)?.api.setActive();
    const reportLayout = () => {
      const primary = primaryGroup(api);
      for (const group of api.groups) {
        if (group.header.hidden !== (group === primary)) group.header.hidden = group === primary;
      }
      const group = api.activeGroup;
      onLayout(host.repo, api, group?.api.location.type === "floating" ? "floating" : group === primary ? "tab" : "docked");
    };
    reportLayout();
    let frame: number;
    const changed = () => {
      cancelAnimationFrame(frame);
      frame = requestAnimationFrame(() => {
        const current = inputs.current;
        const ids = new Set(api.panels.map((panel) => panel.id));
        const remaining = current.tabs.filter((tab) => ids.has(tabId(tab)));
        if (ids.has("diff") && !remaining.some((tab) => tab.type === "diff")) remaining.push({ type: "diff" });
        const selected = api.activePanel?.id ?? "";
        reportLayout();
        try { localStorage.setItem(cacheKey, JSON.stringify(api.toJSON())); } catch { /* optional storage */ }
        if (remaining.length !== current.tabs.length || selected !== current.active) {
          current.onChange(remaining, selected);
        }
      });
    };
    const listeners = [
      api.onDidAddGroup(() => reportLayout()),
      api.onDidLayoutChange(changed),
      api.onDidActivePanelChange(changed),
      api.onDidRemovePanel(changed),
    ];
    return () => {
      cancelAnimationFrame(frame);
      listeners.forEach((listener) => listener.dispose());
    };
  }, [api, cacheKey, host.repo, onLayout]);

  useEffect(() => {
    if (!api) return;
    applyTabs(api, tabs, active);
    if (floatRequest && floatRequest.seq !== handledFloatSeq.current) {
      handledFloatSeq.current = floatRequest.seq;
      placeTool(api, floatRequest.id, "floating");
    }
  }, [api, tabs, active, floatRequest]);

  // Magnetic grid snapping while dragging a floating tool window near dock edges
  useEffect(() => {
    const stage = stageRef.current;
    if (!api || !stage) return;

    let draggingPanelId = "";
    let startX = 0;
    let startY = 0;
    let moved = false;
    let currentEdge: SnapEdge | null = null;

    const cleanupDrag = () => {
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onEnd);
      window.removeEventListener("pointercancel", onEnd);
      draggingPanelId = "";
      moved = false;
      currentEdge = null;
      setSnapEdge(null);
    };

    const onMove = (event: PointerEvent) => {
      if (!draggingPanelId) return;
      if (!moved && Math.hypot(event.clientX - startX, event.clientY - startY) > 12) {
        moved = true;
      }
      if (!moved) return;
      const rect = stage.getBoundingClientRect();
      let next: SnapEdge | null = null;
      if (event.clientX - rect.left <= 24) next = "left";
      else if (rect.right - event.clientX <= 24) next = "right";
      else if (rect.bottom - event.clientY <= 24) next = "bottom";
      if (next !== currentEdge) {
        currentEdge = next;
        setSnapEdge(next);
      }
    };

    const onEnd = () => {
      const targetPanel = draggingPanelId;
      const edge = currentEdge;
      cleanupDrag();
      if (edge && targetPanel) placeTool(api, targetPanel, edge);
    };

    const onDown = (event: PointerEvent) => {
      const target = event.target as HTMLElement | null;
      if (!target || target.closest(".tool-header-actions, .dv-tab")) return;
      const floatingEl = target.closest(".dv-groupview-floating");
      if (!floatingEl || !target.closest(".dv-tabs-and-actions-container")) return;
      const group = api.groups.find((g) => g.element === floatingEl || g.element.contains(floatingEl));
      const panelId = group?.activePanel?.id;
      if (!panelId || !isTool(group?.activePanel?.params?.type)) return;
      draggingPanelId = panelId;
      startX = event.clientX;
      startY = event.clientY;
      moved = false;
      currentEdge = null;
      window.addEventListener("pointermove", onMove);
      window.addEventListener("pointerup", onEnd);
      window.addEventListener("pointercancel", onEnd);
    };

    stage.addEventListener("pointerdown", onDown, true);
    return () => {
      stage.removeEventListener("pointerdown", onDown, true);
      cleanupDrag();
    };
  }, [api]);

  return (
    <HostContext.Provider value={{ host, dirty, onDirty }}>
      <div className="dock-stage" ref={stageRef}>
        <DockviewReact
          className="dockview-theme-talos"
          components={components}
          defaultTabComponent={ToolTitle}
          rightHeaderActionsComponent={ToolHeaderActions}
          floatingGroupBounds="boundedWithinViewport"
          onReady={({ api }) => setApi(api)}
        />
        {snapEdge && (
          <div className={`magnetic-snap-preview is-${snapEdge}`} aria-hidden="true">
            <span>Drop to dock {snapEdge === "bottom" ? "below" : snapEdge}</span>
          </div>
        )}
      </div>
    </HostContext.Provider>
  );
}
