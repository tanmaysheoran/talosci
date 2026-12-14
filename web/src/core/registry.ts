import type { ComponentType } from "react";
import type { ApiClient, FileData, Project, ProjectList, Session } from "./api";
import type { ThemeSpec } from "../themes";
import type { RepoStatusPayload } from "../types";
import type { IconName } from "../components/Icon";

export interface Comparison {
  base: string;
  head: string;
}

export type TabResource = { type: string };
export type FileResource = { type: "file"; rev: string; path: string; file: FileData };

export interface ViewerProps<Resource> {
  client: ApiClient;
  repo: string;
  resource: Resource;
  theme: ThemeSpec;
}

export interface TabProps extends ViewerProps<TabResource> {
  comparison: Comparison;
  selectComparison: (base: string, head: string) => void;
  refreshMetadata: () => void;
  session?: Session;
  mode?: ProjectList["mode"];
  role?: Project["role"];
  status?: RepoStatusPayload;
  version?: number;
  selectHead?: (head: string) => void;
  replaceRef?: (ref: string, replacement: string) => void;
  openFiles?: () => void;
  openFile?: (rev: string, path: string) => void;
  floatReport?: (format: "markdown" | "fsae_design") => void;
}

export function canWrite({ mode, role }: Pick<TabProps, "mode" | "role">) {
  return mode === "local" || role === "write" || role === "admin";
}

interface Registration {
  id: string;
  title: string;
}

export interface Viewer extends Registration {
  match: (resource: FileResource) => boolean;
  component: ComponentType<ViewerProps<FileResource>>;
}

export interface TabType extends Registration {
  icon: IconName;
  component: ComponentType<TabProps>;
}

export interface SidebarProps extends TabProps {
  openFile: (rev: string, path: string) => void;
  activeFile?: { rev?: string; path?: string };
}

export interface SidebarPanel extends Registration {
  icon: IconName;
  component: ComponentType<SidebarProps>;
}

export interface Command extends Registration {
  run: (context: TabProps) => void | Promise<void>;
}

export class Registry {
  private viewers = new Map<string, Viewer>();
  private tabs = new Map<string, TabType>();
  private panels = new Map<string, SidebarPanel>();
  private commands = new Map<string, Command>();

  private register<T extends Registration>(entries: Map<string, T>, entry: T) {
    if (entries.has(entry.id)) throw new Error(`Already registered: ${entry.id}`);
    entries.set(entry.id, entry);
  }

  registerViewer = (entry: Viewer) => this.register(this.viewers, entry);
  registerTabType = (entry: TabType) => this.register(this.tabs, entry);
  registerSidebarPanel = (entry: SidebarPanel) => this.register(this.panels, entry);
  registerCommand = (entry: Command) => this.register(this.commands, entry);

  matchViewers = (resource: FileResource) => [...this.viewers.values()].filter((viewer) => viewer.match(resource));
  tabTypes = () => [...this.tabs.values()];
  getTabType = (id: string) => this.tabs.get(id);
  sidebarPanels = () => [...this.panels.values()];
  listCommands = () => [...this.commands.values()];
  getCommand = (id: string) => this.commands.get(id);
}
