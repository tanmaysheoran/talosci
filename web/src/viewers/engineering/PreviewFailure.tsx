import { useCopy } from "../../core/copy";
import type { FormatReport } from "../../core/formatPreview";

const GUIDE = "https://docs.talosci.com/modelling/models-and-formats/#link-an-export-or-result";
const LINKED_GLB_PATH = /\.(?:blend\d*|ma|mb|cdb|fcstd|sld(?:prt|asm|drw)|f3[dz]|p21)$/i;

export function describeFailure(message: string): { reason: string; code: string | null } {
  const code = /^([a-z0-9]+(?:_[a-z0-9]+)+):\s*(?=\S)/.exec(message);
  const text = (code ? message.slice(code[0].length) : message).trim() || "The preview failed.";
  const sentence = text.charAt(0).toUpperCase() + text.slice(1);
  return { reason: /[.!?]$/.test(sentence) ? sentence : `${sentence}.`, code: code?.[1] ?? null };
}

export function linkDescriptor({ path, content_hash }: Pick<FormatReport, "path" | "content_hash">): string {
  const name = path.split("/").at(-1)!.replace(/\.[^.]+$/, "");
  return JSON.stringify({
    schema: "talos.preview-link.v1",
    source_hash: content_hash ?? "<content_hash of this file>",
    glb_path: `exports/${name}.glb`,
    glb_hash: "<content_hash of the GLB>",
  }, null, 2);
}

function LinkedGlbHelp({ report }: { report: FormatReport }) {
  const copy = useCopy();
  const descriptor = linkDescriptor(report);
  return <details className="engineering-preview-help">
    <summary>Link an exported GLB instead</summary>
    <p>Commit the GLB and this descriptor, named <code>{report.path}.talos-preview.json</code>, in the same snapshot.</p>
    <pre>{descriptor}</pre>
    <div className="engineering-actions">
      <button type="button" className="btn btn-sm" onClick={() => void copy(descriptor, "descriptor")}>Copy descriptor</button>
      <a href={GUIDE} target="_blank" rel="noreferrer">Read the linked GLB guide</a>
    </div>
  </details>;
}

export function PreviewFailure({ report, message, onRetry }: { report: FormatReport; message: string; onRetry: () => void }) {
  const { reason, code } = describeFailure(message);
  const linkable = LINKED_GLB_PATH.test(report.path);
  return <div className="file-content engineering-failure">
    <p role="alert"><strong>{reason}</strong>{code && <> <code className="muted">{code}</code></>}</p>
    <p>{linkable
      ? "Retry, download the file to open it in its own application, or link an exported GLB."
      : "Retry, or download the file to open it in its own application."}</p>
    <button type="button" className="btn btn-sm" onClick={onRetry}>Retry preview</button>
    {linkable && <LinkedGlbHelp report={report} />}
  </div>;
}
