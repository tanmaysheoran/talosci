import { Icon } from "../components/Icon";
import type { SidebarProps } from "../core/registry";
import { registry } from "../plugins";

export function Sidebar({ panel, onSelect, ...props }: SidebarProps & { panel: string; onSelect: (panel: string) => void }) {
  const panels = registry.sidebarPanels();
  const Active = panels.find((item) => item.id === panel)?.component;
  return (
    <aside className={`workbench-sidebar ${Active ? "expanded" : ""}`} aria-label="Project tools">
      <nav aria-label="Sidebar panels">
        {panels.map((item) => (
          <button type="button" className="btn btn-sm" key={item.id} title={item.title}
            aria-label={item.title} aria-pressed={panel === item.id}
            onClick={() => onSelect(panel === item.id ? "" : item.id)}>
            <Icon name={item.icon} size={18} />
          </button>
        ))}
      </nav>
      {Active && <div className="workbench-sidebar-body"><Active {...props} /></div>}
    </aside>
  );
}
