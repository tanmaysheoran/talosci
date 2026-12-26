import { useMemo, useRef, useState, type ChangeEvent, type ReactNode } from "react";
import { fromFileList, type StagedUploadFile } from "../../core/dropFiles";
import type { UploadResponse } from "../../core/upload";
import { useSession } from "../../app/SessionContext";
import { DropZone } from "./DropZone";
import { UploadDialog } from "./UploadDialog";

export interface Uploads {
  pickFiles: () => void;
  pickFolder: () => void;
  openDialog: (folder: string, files?: StagedUploadFile[]) => void;
  elements: ReactNode;
}

const PICK_FOLDER = { webkitdirectory: "", directory: "" } as Record<string, string>;

export function useUploads({ enabled, repo, branch, parent, folder, paths, dropTarget, onDropTarget, onUploaded }: {
  enabled: boolean;
  repo: string;
  branch: string;
  parent: string | null;
  folder: string;
  paths: ReadonlySet<string>;
  dropTarget: string | null;
  onDropTarget: (folder: string | null) => void;
  onUploaded: (response: UploadResponse) => void;
}): Uploads {
  const { client } = useSession();
  const filesInput = useRef<HTMLInputElement>(null);
  const folderInput = useRef<HTMLInputElement>(null);
  const [staged, setStaged] = useState<{ folder: string; files: StagedUploadFile[] } | null>(null);
  const none = useMemo<StagedUploadFile[]>(() => [], []);

  const openDialog = (into: string, files: StagedUploadFile[] = none) => setStaged({ folder: into, files });
  const onPicked = (event: ChangeEvent<HTMLInputElement>) => {
    const picked = fromFileList(Array.from(event.target.files ?? []));
    event.target.value = "";
    if (picked.length > 0) openDialog(folder, picked);
  };

  return {
    pickFiles: () => filesInput.current?.click(),
    pickFolder: () => folderInput.current?.click(),
    openDialog,
    elements: (
      <>
        {enabled && (
          <>
            <input ref={filesInput} type="file" multiple hidden aria-label="Upload files input" onChange={onPicked} />
            <input
              ref={folderInput}
              type="file"
              multiple
              hidden
              aria-label="Upload folder input"
              {...PICK_FOLDER}
              onChange={onPicked}
            />
          </>
        )}
        <DropZone
          enabled={enabled}
          folder={folder}
          target={dropTarget}
          onTarget={onDropTarget}
          onDropFiles={(files, into) => openDialog(into, files)}
        />
        <UploadDialog
          open={staged !== null}
          repo={repo}
          branch={branch}
          parent={parent}
          targetDir={staged?.folder ?? folder}
          existingPaths={paths}
          initialFiles={staged?.files ?? none}
          client={client}
          onClose={() => setStaged(null)}
          onUploaded={onUploaded}
        />
      </>
    ),
  };
}
