import { useEffect, useRef, useState } from "react";
import { extractDroppedFiles, type StagedUploadFile } from "../../core/dropFiles";

export const DROP_FOLDER = "data-drop-folder";

function hasFiles(event: DragEvent): boolean {
  return Array.from(event.dataTransfer?.types ?? []).includes("Files");
}

function folderUnder(event: DragEvent): string | null {
  const target = event.target instanceof Element ? event.target.closest(`[${DROP_FOLDER}]`) : null;
  return target?.getAttribute(DROP_FOLDER) ?? null;
}

export function DropZone({ enabled, folder, target, onTarget, onDropFiles }: {
  enabled: boolean;
  folder: string;
  target: string | null;
  onTarget: (folder: string | null) => void;
  onDropFiles: (files: StagedUploadFile[], folder: string) => void;
}) {
  const [dragging, setDragging] = useState(false);
  const latest = useRef({ folder, onTarget, onDropFiles });

  useEffect(() => {
    latest.current = { folder, onTarget, onDropFiles };
  });

  useEffect(() => {
    if (!enabled) return;
    let depth = 0;

    const finish = () => {
      depth = 0;
      setDragging(false);
      latest.current.onTarget(null);
    };
    const onDragEnter = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      depth += 1;
      setDragging(true);
    };
    const onDragOver = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      event.preventDefault();
      if (event.dataTransfer) event.dataTransfer.dropEffect = "copy";
      latest.current.onTarget(folderUnder(event));
    };
    const onDragLeave = (event: DragEvent) => {
      if (!hasFiles(event)) return;
      depth = Math.max(0, depth - 1);
      if (depth === 0) finish();
    };
    const onDrop = (event: DragEvent) => {
      if (!event.dataTransfer || !hasFiles(event)) return;
      event.preventDefault();
      const into = folderUnder(event) ?? latest.current.folder;
      finish();
      void extractDroppedFiles(event.dataTransfer).then((files) => {
        if (files.length > 0) latest.current.onDropFiles(files, into);
      });
    };

    window.addEventListener("dragenter", onDragEnter);
    window.addEventListener("dragover", onDragOver);
    window.addEventListener("dragleave", onDragLeave);
    window.addEventListener("drop", onDrop);
    return () => {
      finish();
      window.removeEventListener("dragenter", onDragEnter);
      window.removeEventListener("dragover", onDragOver);
      window.removeEventListener("dragleave", onDragLeave);
      window.removeEventListener("drop", onDrop);
    };
  }, [enabled]);

  if (!dragging) return null;
  return (
    <div className="drop-hint" role="region" aria-label="Drop files to upload">
      Upload to <span className="mono">{(target ?? folder) || "the top folder"}</span>
    </div>
  );
}
