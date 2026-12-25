import { appRoot } from "./api";
import { offsetHeaders } from "./timePreferences";
import type { StagedUploadFile } from "./dropFiles";

export interface UploadProgress {
  phase: "uploading" | "processing";
  percent: number;
  loaded: number;
  total: number;
}

export interface UploadedFileRecord {
  path: string;
  artifact_id: string | null;
  encoding: string | null;
  fallback_reason: string | null;
  normalized: {
    from: string;
    to: string;
    units: string;
    scale: number;
    triangles: number;
  } | null;
}

export interface UploadResponse {
  snapshot_id: string;
  branch: string;
  files: UploadedFileRecord[];
}

export class UploadError extends Error {
  constructor(
    readonly status: number,
    detail: string,
    readonly conflicts: string[] = [],
  ) {
    super(detail);
  }
}

export interface XhrLike {
  open(method: string, url: string): void;
  setRequestHeader(name: string, value: string): void;
  send(body: FormData): void;
  abort(): void;
  status: number;
  responseText: string;
  upload: {
    onprogress: ((event: { lengthComputable: boolean; loaded: number; total: number }) => void) | null;
    onload: (() => void) | null;
  };
  onload: (() => void) | null;
  onerror: (() => void) | null;
  onabort: (() => void) | null;
}

export function xhrUpload<T>(
  url: string,
  formData: FormData,
  options: {
    onProgress?: (progress: UploadProgress) => void;
    signal?: AbortSignal;
    createXhr?: () => XhrLike;
  } = {},
): Promise<T> {
  return new Promise<T>((resolve, reject) => {
    const xhr: XhrLike = options.createXhr
      ? options.createXhr()
      : (new XMLHttpRequest() as unknown as XhrLike);
    xhr.open("POST", url);
    for (const [name, value] of Object.entries({ "X-Talos-Request": "1", ...offsetHeaders() })) {
      xhr.setRequestHeader(name, value);
    }

    const onAbort = () => xhr.abort();
    options.signal?.addEventListener("abort", onAbort, { once: true });

    xhr.upload.onprogress = (event) => {
      const percent = event.lengthComputable && event.total > 0
        ? Math.min(100, Math.round((event.loaded / event.total) * 100))
        : 0;
      options.onProgress?.({
        phase: "uploading",
        percent,
        loaded: event.loaded,
        total: event.total,
      });
    };

    xhr.upload.onload = () => {
      options.onProgress?.({
        phase: "processing",
        percent: 100,
        loaded: 1,
        total: 1,
      });
    };

    const cleanup = () => {
      options.signal?.removeEventListener("abort", onAbort);
    };

    xhr.onload = () => {
      cleanup();
      let parsed: Record<string, unknown> | null = null;
      try {
        parsed = xhr.responseText ? (JSON.parse(xhr.responseText) as Record<string, unknown>) : null;
      } catch {
        parsed = null;
      }
      if (xhr.status >= 200 && xhr.status < 300) {
        resolve(parsed as T);
        return;
      }
      const detail = typeof parsed?.detail === "string"
        ? parsed.detail
        : `Upload failed (${xhr.status})`;
      const conflicts = Array.isArray(parsed?.conflicts)
        ? parsed.conflicts.filter((c): c is string => typeof c === "string")
        : [];
      reject(new UploadError(xhr.status, detail, conflicts));
    };

    xhr.onerror = () => {
      cleanup();
      reject(new UploadError(0, "Network error while uploading files."));
    };

    xhr.onabort = () => {
      cleanup();
      reject(new UploadError(0, "Upload cancelled."));
    };

    xhr.send(formData);
  });
}

export interface RepoUploadOptions {
  branch: string;
  parent: string | null;
  message: string;
  targetDir?: string;
  replace?: boolean;
  extractZip?: boolean;
  stlAscii?: "convert" | "keep";
  stlUnits?: "mm" | "cm" | "m" | "in";
  onProgress?: (progress: UploadProgress) => void;
  signal?: AbortSignal;
}

export function uploadFilesToRepo(
  repo: string,
  items: readonly StagedUploadFile[],
  options: RepoUploadOptions,
): Promise<UploadResponse> {
  const form = new FormData();
  form.append("branch", options.branch);
  form.append("parent", options.parent ?? "");
  form.append("message", options.message);
  if (options.targetDir) form.append("target_dir", options.targetDir);
  if (options.replace) form.append("replace", "true");
  if (options.extractZip) form.append("extract_zip", "true");
  if (options.stlAscii) form.append("stl_ascii", options.stlAscii);
  if (options.stlUnits) form.append("stl_units", options.stlUnits);

  for (const item of items) {
    form.append("files[]", item.file, item.file.name);
    form.append("paths[]", item.path);
  }

  const endpoint = new URL(`api/repos/${encodeURIComponent(repo)}/uploads`, appRoot()).toString();
  return xhrUpload<UploadResponse>(endpoint, form, {
    onProgress: options.onProgress,
    signal: options.signal,
  });
}
