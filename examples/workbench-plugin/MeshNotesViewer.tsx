import { useResource } from "../core/useResource";
import type { FileResource, Registry, ViewerProps } from "../core/registry";
import { useCallback } from "react";

function MeshNotesViewer({ resource }: ViewerProps<FileResource>) {
  const read = useCallback(() => resource.file.data.text(), [resource.file]);
  const { data, error } = useResource(read);
  return <pre className="file-content">{error ?? data ?? "Reading mesh notes…"}</pre>;
}

export function registerMeshNotes(registry: Registry) {
  registry.registerViewer({
    id: "example.mesh-notes",
    title: "Mesh Notes",
    match: (resource) => resource.path.endsWith(".mesh-notes.md"),
    component: MeshNotesViewer,
  });
}
