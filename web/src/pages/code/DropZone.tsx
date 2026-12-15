import React, { useEffect, useState } from "react";
import { Icon } from "../../components/ui/Icon";
import { extractDroppedFiles, type StagedUploadFile } from "../../core/dropFiles";

export const DropZone: React.FC<{
  enabled: boolean;
  onDropFiles: (files: StagedUploadFile[]) => void;
}> = ({ enabled, onDropFiles }) => {
  const [dragging, setDragging] = useState(false);

  useEffect(() => {
    if (!enabled) {
      setDragging(false);
      return;
    }
    let depth = 0;

    const hasFiles = (e: DragEvent) =>
      Array.from(e.dataTransfer?.types ?? []).includes("Files");

    const onDragEnter = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      depth += 1;
      setDragging(true);
    };

    const onDragOver = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      e.preventDefault();
      if (e.dataTransfer) e.dataTransfer.dropEffect = "copy";
    };

    const onDragLeave = (e: DragEvent) => {
      if (!hasFiles(e)) return;
      depth = Math.max(0, depth - 1);
      if (depth === 0) setDragging(false);
    };

    const onDrop = (e: DragEvent) => {
      if (!e.dataTransfer) return;
      e.preventDefault();
      depth = 0;
      setDragging(false);
      // Extract synchronously before awaiting so DataTransfer items remain valid
      const promise = extractDroppedFiles(e.dataTransfer);
      void promise.then((files) => {
        if (files.length > 0) onDropFiles(files);
      });
    };

    window.addEventListener("dragenter", onDragEnter);
    window.addEventListener("dragover", onDragOver);
    window.addEventListener("dragleave", onDragLeave);
    window.addEventListener("drop", onDrop);
    return () => {
      window.removeEventListener("dragenter", onDragEnter);
      window.removeEventListener("dragover", onDragOver);
      window.removeEventListener("dragleave", onDragLeave);
      window.removeEventListener("drop", onDrop);
    };
  }, [enabled, onDropFiles]);

  if (!dragging) return null;

  return (
    <div className="dropzone-overlay" role="region" aria-label="Drop files to upload">
      <div className="dropzone-card">
        <Icon name="upload" size={28} />
        <h2>Drop files, folders, STLs, or .zip archives</h2>
        <p>Files will be staged for upload to the current branch.</p>
      </div>
    </div>
  );
};
