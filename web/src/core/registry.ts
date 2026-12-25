import type { ComponentType } from "react";
import type { ApiClient, FileData, Project, ProjectList } from "./api";
import type { FormatReport } from "./formatPreview";
import type { ThemeSpec } from "../themes";

export interface Comparison {
  base: string;
  head: string;
}

export type FileResource = { type: "file"; rev: string; path: string; file: FileData };
export type FileDescriptorResource = { type: "file-descriptor"; report: FormatReport };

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

export interface DescriptorViewer extends Registration {
  match: (path: string) => boolean;
  component: ComponentType<ViewerProps<FileDescriptorResource>>;
}

export class Registry {
  private viewers = new Map<string, Viewer>();
  private descriptorViewers = new Map<string, DescriptorViewer>();

  registerViewer = (entry: Viewer) => {
    if (this.viewers.has(entry.id)) throw new Error(`Already registered: ${entry.id}`);
    this.viewers.set(entry.id, entry);
  };

  matchViewers = (resource: FileResource) =>
    [...this.viewers.values()].filter((viewer) => viewer.match(resource));

  registerDescriptorViewer = (entry: DescriptorViewer) => {
    if (this.descriptorViewers.has(entry.id)) throw new Error(`Already registered: ${entry.id}`);
    this.descriptorViewers.set(entry.id, entry);
  };

  matchDescriptorViewer = (path: string) =>
    [...this.descriptorViewers.values()].find((viewer) => viewer.match(path));
}
