import React, { useEffect, useRef, useState } from "react";
import { Icon } from "../../components/ui/Icon";

export const AddFileMenu: React.FC<{
  onCreateFile: () => void;
  onUploadFiles: () => void;
  onUploadFolder: () => void;
  onOpenUploadDialog: () => void;
}> = ({ onCreateFile, onUploadFiles, onUploadFolder, onOpenUploadDialog }) => {
  const [open, setOpen] = useState(false);
  const wrapRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onDown = (event: MouseEvent) => {
      if (wrapRef.current && !wrapRef.current.contains(event.target as Node)) {
        setOpen(false);
      }
    };
    window.addEventListener("mousedown", onDown);
    return () => window.removeEventListener("mousedown", onDown);
  }, [open]);

  return (
    <div className="dropdown-wrap" ref={wrapRef}>
      <button
        type="button"
        className="btn btn-sm btn-primary"
        aria-haspopup="menu"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
      >
        <Icon name="plus" size={14} />
        <span>Add file ▾</span>
      </button>

      {open && (
        <div className="dropdown-menu" role="menu">
          <button
            type="button"
            role="menuitem"
            className="dropdown-item"
            onClick={() => {
              setOpen(false);
              onUploadFiles();
            }}
          >
            <Icon name="upload" size={14} />
            <span>Upload files / .zip</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="dropdown-item"
            onClick={() => {
              setOpen(false);
              onUploadFolder();
            }}
          >
            <Icon name="folder" size={14} />
            <span>Upload folder</span>
          </button>
          <button
            type="button"
            role="menuitem"
            className="dropdown-item"
            onClick={() => {
              setOpen(false);
              onOpenUploadDialog();
            }}
          >
            <Icon name="cube" size={14} />
            <span>Upload dialog…</span>
          </button>
          <div className="dropdown-sep" />
          <button
            type="button"
            role="menuitem"
            className="dropdown-item"
            onClick={() => {
              setOpen(false);
              onCreateFile();
            }}
          >
            <Icon name="file" size={14} />
            <span>Create new file</span>
          </button>
        </div>
      )}
    </div>
  );
};
