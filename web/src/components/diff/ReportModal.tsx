import { useCallback, useEffect, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { useReportFormats } from "../../app/PluginsContext";
import type { ApiClient, ReportFormat } from "../../core/api";
import { copyText } from "../../core/clipboard";
import { useResource } from "../../core/useResource";
import { Icon } from "../ui/Icon";
import { MarkdownDocument } from "../ui/MarkdownDocument";

export type { ReportFormat } from "../../core/api";

interface ReportViewerProps {
  client: ApiClient;
  repo: string;
  baseRef: string;
  headRef: string;
  initialFormat: ReportFormat;
  headerActions?: (format: ReportFormat) => ReactNode;
}

export function ReportViewer({ client, repo, baseRef, headRef, initialFormat, headerActions }: ReportViewerProps) {
  const formats = useReportFormats(client);
  const [choice, setFormat] = useState<ReportFormat>(initialFormat);
  const format = formats.includes(choice) ? choice : "markdown";
  const [raw, setRaw] = useState(false);
  const [copyStatus, setCopyStatus] = useState("");
  const load = useCallback(() => client.report(repo, baseRef, headRef, format), [client, repo, baseRef, headRef, format]);
  const { data: content, error, loading } = useResource(load);

  useEffect(() => {
    setFormat(initialFormat);
    setCopyStatus("");
  }, [initialFormat]);

  function download() {
    if (content === null) return;
    const url = URL.createObjectURL(new Blob([content], { type: "text/markdown;charset=utf-8" }));
    const link = document.createElement("a");
    link.href = url;
    const prefix = format === "fsae_design" ? "talos-fsae-design" : "talos-review";
    link.download = `${prefix}-${baseRef}-to-${headRef}.md`.replace(/[^a-zA-Z0-9._-]/g, "_");
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }

  return (
    <div className="report-sheet">
      <header className="report-toolbar">
        <div className="cad-seg-bar" role="group" aria-label="Report format">
          {formats.map((id) => (
            <button key={id} type="button" aria-pressed={format === id}
              className={`cad-seg-btn ${format === id ? "is-active" : ""}`}
              onClick={() => { setFormat(id); setCopyStatus(""); }}>
              {id === "markdown" ? "Engineering review" : "FSAE brief"}
            </button>
          ))}
        </div>
        {headerActions && <div className="report-header-actions">{headerActions(format)}</div>}
      </header>
      <div className="modal-body-scroll" key={format}>
        {loading ? <p className="md-doc" role="status">Loading report…</p>
          : error ? <p className="md-doc" role="alert">{error}</p>
          : raw ? <pre className="modal-pre">{content}</pre>
          : <MarkdownDocument report source={content ?? ""} />}
      </div>
      <footer className="report-toolbar">
        <div className="cad-seg-bar" role="group" aria-label="Report display">
          <button type="button" className={`cad-seg-btn ${raw ? "" : "is-active"}`} aria-pressed={!raw}
            onClick={() => setRaw(false)}>Rendered</button>
          <button type="button" className={`cad-seg-btn ${raw ? "is-active" : ""}`} aria-pressed={raw}
            onClick={() => setRaw(true)}>Markdown</button>
        </div>
        <div className="report-exports">
          {copyStatus && <span role="status">{copyStatus}</span>}
          <button type="button" className="btn btn-sm" disabled={content === null} onClick={download}>Download .md</button>
          <button type="button" className="btn btn-sm" disabled={content === null} onClick={async () => {
            try { await copyText(content!); setCopyStatus("Report copied."); }
            catch (error) { setCopyStatus(error instanceof Error ? error.message : "Unable to copy report."); }
          }}>Copy</button>
        </div>
      </footer>
    </div>
  );
}

interface ReportModalProps {
  client: ApiClient;
  repo: string;
  baseRef: string;
  headRef: string;
  initialFormat: ReportFormat;
  onFloat?: (format: ReportFormat) => void;
  onClose: () => void;
}

export function ReportModal({ client, repo, baseRef, headRef, initialFormat, onFloat, onClose }: ReportModalProps) {
  const dialog = useRef<HTMLDialogElement>(null);
  const closeButton = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    const element = dialog.current!;
    const previous = document.activeElement;
    element.showModal();
    closeButton.current?.focus({ preventScroll: true });
    return () => {
      element.close();
      if (previous instanceof HTMLElement) previous.focus({ preventScroll: true });
    };
  }, []);

  return createPortal(
    <dialog ref={dialog} className="report-dialog" aria-label="Review report"
      onCancel={(event) => { event.preventDefault(); onClose(); }}
      onClick={(event) => { if (event.target === event.currentTarget) onClose(); }}>
      <ReportViewer
        client={client}
        repo={repo}
        baseRef={baseRef}
        headRef={headRef}
        initialFormat={initialFormat}
        headerActions={(format) => (
          <>
            {onFloat && (
              <button type="button" className="btn btn-sm" onClick={() => { onClose(); onFloat(format); }}>
                <Icon name="float" size={14} />Float window
              </button>
            )}
            <button type="button" ref={closeButton} className="btn btn-sm" onClick={onClose}>Close</button>
          </>
        )}
      />
    </dialog>,
    document.body,
  );
}
