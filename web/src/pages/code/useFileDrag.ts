import type { DragEvent } from "react";
import { DROP_FOLDER } from "./DropZone";

const PATHS_TYPE = "application/x-talos-paths";

export function useFileDrag({ enabled, onTarget, onMove }: {
  enabled: boolean;
  onTarget: (folder: string | null) => void;
  onMove: (paths: string[], folder: string) => void;
}) {
  const source = (paths: () => string[]) => enabled ? {
    draggable: true,
    onDragStart: ({ dataTransfer }: DragEvent) => {
      dataTransfer.clearData();
      dataTransfer.setData(PATHS_TYPE, JSON.stringify(paths()));
      dataTransfer.effectAllowed = "move";
    },
    onDragEnd: () => onTarget(null),
  } : {};

  const target = (folder: string) => enabled ? {
    [DROP_FOLDER]: folder,
    onDragOver: (event: DragEvent) => {
      if (!event.dataTransfer.types.includes(PATHS_TYPE)) return;
      event.preventDefault();
      event.dataTransfer.dropEffect = "move";
      onTarget(folder);
    },
    onDragLeave: (event: DragEvent) => {
      if (!event.dataTransfer.types.includes(PATHS_TYPE)) return;
      if (!event.currentTarget.contains(event.relatedTarget as Node | null)) onTarget(null);
    },
    onDrop: (event: DragEvent) => {
      const data = event.dataTransfer.getData(PATHS_TYPE);
      if (!data) return;
      event.preventDefault();
      onTarget(null);
      onMove((JSON.parse(data) as string[]).filter((path) => path !== folder), folder);
    },
  } : {};

  return { source, target };
}
