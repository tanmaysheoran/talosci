import type { ReactNode } from "react";
import { Icon, type IconName } from "../components/ui/Icon";

export function WorkspaceEmpty({ icon, title, children, action }: {
  icon: IconName;
  title: string;
  children: ReactNode;
  action?: ReactNode;
}) {
  return <section className="workspace-empty">
    <div className="workspace-empty-content">
      <div className="workspace-empty-icon"><Icon name={icon} size={21} /></div>
      <h1>{title}</h1>
      <p>{children}</p>
      {action}
    </div>
  </section>;
}
