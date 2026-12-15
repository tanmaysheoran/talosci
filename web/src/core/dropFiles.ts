export interface StagedUploadFile {
  file: File;
  path: string;
}

const JUNK_NAMES = new Set([".ds_store", "thumbs.db", "desktop.ini"]);

export function isJunkPath(relPath: string): boolean {
  const parts = relPath.split("/").filter(Boolean);
  if (parts.length === 0) return true;
  if (parts.some((p) => p === "__MACOSX")) return true;
  const last = parts[parts.length - 1];
  return JUNK_NAMES.has(last.toLowerCase()) || last.startsWith("._");
}

interface EntryLike {
  isFile: boolean;
  isDirectory: boolean;
  name: string;
  fullPath?: string;
  file?: (success: (f: File) => void, error?: (err: unknown) => void) => void;
  createReader?: () => {
    readEntries: (
      success: (entries: EntryLike[]) => void,
      error?: (err: unknown) => void,
    ) => void;
  };
}

function readAllEntries(reader: NonNullable<EntryLike["createReader"]> extends () => infer R ? R : never): Promise<EntryLike[]> {
  return new Promise((resolve, reject) => {
    const all: EntryLike[] = [];
    const step = () => {
      reader.readEntries(
        (batch) => {
          if (batch.length === 0) {
            resolve(all);
          } else {
            all.push(...batch);
            step();
          }
        },
        reject,
      );
    };
    step();
  });
}

async function walkEntry(entry: EntryLike, prefix: string): Promise<StagedUploadFile[]> {
  const rel = prefix ? `${prefix}/${entry.name}` : entry.name;
  if (isJunkPath(rel)) return [];

  if (entry.isFile && entry.file) {
    const file = await new Promise<File>((resolve, reject) => {
      entry.file!(resolve, reject);
    });
    return [{ file, path: rel }];
  }

  if (entry.isDirectory && entry.createReader) {
    const reader = entry.createReader();
    const children = await readAllEntries(reader);
    const out: StagedUploadFile[] = [];
    for (const child of children) {
      const sub = await walkEntry(child, rel);
      out.push(...sub);
    }
    return out;
  }

  return [];
}

/**
 * Extract files and nested directories from a DataTransfer drop event.
 * Calls `webkitGetAsEntry()` synchronously before awaiting so browsers do not clear items.
 */
export function extractDroppedFiles(dataTransfer: DataTransfer): Promise<StagedUploadFile[]> {
  const items = dataTransfer.items ? Array.from(dataTransfer.items) : [];
  const entries: EntryLike[] = [];
  const fallbackFiles: File[] = [];

  for (const item of items) {
    if (item.kind !== "file") continue;
    const maybeGetEntry = (item as DataTransferItem & { webkitGetAsEntry?: () => EntryLike | null }).webkitGetAsEntry;
    const entry = typeof maybeGetEntry === "function" ? maybeGetEntry.call(item) : null;
    if (entry) {
      entries.push(entry);
    } else {
      const f = item.getAsFile();
      if (f) fallbackFiles.push(f);
    }
  }

  if (entries.length > 0) {
    return (async () => {
      const out: StagedUploadFile[] = [];
      for (const entry of entries) {
        out.push(...(await walkEntry(entry, "")));
      }
      for (const f of fallbackFiles) {
        if (!isJunkPath(f.name)) out.push({ file: f, path: f.name });
      }
      return out;
    })();
  }

  const list = dataTransfer.files ? Array.from(dataTransfer.files) : fallbackFiles;
  return Promise.resolve(fromFileList(list));
}

export function fromFileList(files: Iterable<File>): StagedUploadFile[] {
  const out: StagedUploadFile[] = [];
  for (const file of files) {
    const rawRel = (file as File & { webkitRelativePath?: string }).webkitRelativePath || file.name;
    const clean = rawRel.replace(/^\/+/, "");
    if (!isJunkPath(clean)) {
      out.push({ file, path: clean });
    }
  }
  return out;
}
