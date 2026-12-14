import { useEffect, useRef } from "react";
import { Icon } from "../components/Icon";
import type { TabType } from "../core/registry";
import { tabId, type TabLink } from "../core/router";
import type { PlacementAction, ToolPlacement } from "./TabDock";

interface Props {
  tabs: TabLink[];
  active: string;
  dirty: ReadonlySet<string> | undefined;
  views: TabType[];
  placement?: ToolPlacement;
  onSelect: (tab: TabLink) => void;
  onClose: (id: string) => void;
  onPlace: (action: PlacementAction) => void;
}

export function WorkspaceTabs({ tabs, active, dirty, views, placement, onSelect, onClose, onPlace }: Props) {
  const activeButton = useRef<HTMLButtonElement>(null);
  const strip = useRef<HTMLElement>(null);
  const focusAfterClose = useRef(false);
  useEffect(() => {
    const container = strip.current;
    const tab = activeButton.current?.closest(".workspace-tab") ?? activeButton.current;
    if (container && tab) {
      const viewport = container.getBoundingClientRect();
      const bounds = tab.getBoundingClientRect();
      if (bounds.left < viewport.left) container.scrollLeft += bounds.left - viewport.left;
      else if (bounds.right > viewport.right) container.scrollLeft += bounds.right - viewport.right;
    }
    if (focusAfterClose.current) {
      (activeButton.current ?? container?.querySelector("button"))?.focus({ preventScroll: true });
      focusAfterClose.current = false;
    }
  }, [active, tabs.length]);

  return (
    <div className="workspace-tab-toolbar">
      <nav className="workspace-tabs" aria-label="Workspace tabs" ref={strip}>
        <div className="nav-tabs">
          {views.map(({ id, title }) => (
            <button
              key={id}
              type="button"
              className={`nav-tab${active === id ? " is-active" : ""}`}
              ref={active === id ? activeButton : undefined}
              aria-pressed={active === id}
              onClick={() => onSelect({ type: id })}
            >
              {title}
            </button>
          ))}
        </div>
        {tabs.length > 0 && <span className="workspace-tabs-sep" aria-hidden="true" />}
        {tabs.map((tab) => {
          const id = tabId(tab);
          const label = tab.type === "report" ? "Review report" : tab.path?.split("/").pop() ?? tab.type;
          const isDirty = dirty?.has(id);
          const close = () => {
            if (isDirty && !window.confirm("Discard unsaved changes?")) return;
            focusAfterClose.current = true;
            onClose(id);
          };
          return (
            <div key={id} className={`workspace-tab file-tab${active === id ? " is-active" : ""}`} onAuxClick={(event) => {
              if (event.button === 1) { event.preventDefault(); close(); }
            }}>
              <button type="button" className="workspace-tab-select" ref={active === id ? activeButton : undefined}
                title={tab.path ?? label} aria-label={label} aria-pressed={active === id} onClick={() => onSelect(tab)}>
                <Icon name="file" size={13} />
                <span>{label}</span>
                {isDirty && <span className="tab-dirty" role="img" aria-label="Unsaved changes" title="Unsaved changes">*</span>}
              </button>
              <button type="button" className="dock-action" aria-label={`Close ${label}`} title={`Close ${label}`}
                onClick={close}><Icon name="close" size={13} /></button>
            </div>
          );
        })}
      </nav>
      {placement && (
        <div className="panel-placement-bar" role="group" aria-label="Panel placement">
          {placement !== "floating" && (
            <button type="button" className="btn btn-sm" aria-label="Float panel" title="Float panel"
              onClick={() => onPlace("floating")}>
              <Icon name="float" size={13} />
              <span>Float</span>
            </button>
          )}
          {placement !== "docked" && (
            <>
              <button type="button" className="btn btn-sm" aria-label="Dock right" title="Dock right"
                onClick={() => onPlace("right")}>
                <Icon name="split-right" size={13} />
                <span>Dock right</span>
              </button>
              <button type="button" className="btn btn-sm" aria-label="Dock below" title="Dock below"
                onClick={() => onPlace("bottom")}>
                <Icon name="split-below" size={13} />
                <span>Dock below</span>
              </button>
            </>
          )}
          {placement !== "tab" && (
            <button type="button" className="btn btn-sm" aria-label="Return to tabs" title="Return to tabs"
              onClick={() => onPlace("tab")}>
              <Icon name="dock-tab" size={13} />
              <span>Return to tabs</span>
            </button>
          )}
        </div>
      )}
    </div>
  );
}
