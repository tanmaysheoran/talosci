import { describe, expect, it } from "vitest";
import { UploadError, xhrUpload, type UploadProgress, type XhrLike } from "./upload";

function makeFakeXhr() {
  const headers: Record<string, string> = {};
  const xhr: XhrLike = {
    open: () => {},
    setRequestHeader: (k, v) => { headers[k] = v; },
    send: () => {},
    abort: () => { xhr.onabort?.(); },
    status: 201,
    responseText: JSON.stringify({ snapshot_id: "abc", branch: "main", files: [] }),
    upload: { onprogress: null, onload: null },
    onload: null,
    onerror: null,
    onabort: null,
  };
  return { xhr, headers };
}

describe("xhrUpload", () => {
  it("sends X-Talos-Request, never sets Content-Type, and reports upload + processing phases", async () => {
    const { xhr, headers } = makeFakeXhr();
    const events: UploadProgress[] = [];

    const promise = xhrUpload<{ snapshot_id: string }>("/api/repos/wing/uploads", new FormData(), {
      createXhr: () => xhr,
      onProgress: (p) => events.push(p),
    });

    xhr.upload.onprogress?.({ lengthComputable: true, loaded: 50, total: 100 });
    xhr.upload.onload?.();
    xhr.onload?.();

    const result = await promise;
    expect(result.snapshot_id).toBe("abc");
    expect(headers["X-Talos-Request"]).toBe("1");
    expect(headers["Content-Type"]).toBeUndefined();
    expect(events.map((e) => [e.phase, e.percent])).toEqual([
      ["uploading", 50],
      ["processing", 100],
    ]);
  });

  it("parses 409 conflicts into UploadError", async () => {
    const { xhr } = makeFakeXhr();
    xhr.status = 409;
    xhr.responseText = JSON.stringify({
      detail: "1 path(s) already exist.",
      conflicts: ["cad/wing.stl"],
    });

    const promise = xhrUpload("/api/repos/wing/uploads", new FormData(), {
      createXhr: () => xhr,
    });
    xhr.onload?.();

    await expect(promise).rejects.toMatchObject({
      status: 409,
      conflicts: ["cad/wing.stl"],
    } satisfies Partial<UploadError>);
  });
});
