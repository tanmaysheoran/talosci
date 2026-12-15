import type { ComponentType } from "react";
import type { ApiClient, FileData, Project, ProjectList } from "./api";
import type { ThemeSpec } from "../themes";

export interface Comparison {
  base: string;
  head: string;
}

export type FileResource = { type: "file"; rev: string; path: string; file: FileData };

export interface ViewerProps<Resource> {
  client: ApiClient;
  repo: string;
  resource: Resource;
  theme: ThemeSpec;
}

export function canWrite({ mode, role }: { mode?: ProjectList["mode"]; role?: Project["role"] }) {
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

export class Registry {
  private viewers = new Map<string, Viewer>();

  registerViewer = (entry: Viewer) => {
    if (this.viewers.has(entry.id)) throw new Error(`Already registered: ${entry.id}`);
    this.viewers.set(entry.id, entry);
  };

  matchViewers = (resource: FileResource) =>
    [...this.viewers.values()].filter((viewer) => viewer.match(resource));
}
