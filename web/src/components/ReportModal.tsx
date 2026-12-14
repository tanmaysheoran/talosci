import React, { useEffect, useMemo, useState } from "react";
import { fetchReportMarkdown } from "../api";

export type ReportFormat = "markdown" | "fsae_design";

interface ReportModalProps {
  baseRef: string;
  headRef: string;
  initialFormat: ReportFormat;
  onClose: () => void;
}

type Alignment = "left" | "right" | "center";

type MdBlock =
  | { type: "h1" | "h2" | "h3"; text: string }
  | { type: "blockquote"; text: string }
  | { type: "paragraph"; text: string }
  | { type: "list"; items: string[] }
  | { type: "checklist"; items: Array<{ checked: boolean; text: string }> }
  | { type: "table"; headers: string[]; aligns: Alignment[]; rows: string[][] };

function parseTableCells(line: string): string[] {
  const trimmed = line.trim().replace(/^\|/, "").replace(/\|$/, "");
  return trimmed.split("|").map((c) => c.trim());
}

function isTableSeparator(line: string): boolean {
  const cells = parseTableCells(line);
  return cells.length > 0 && cells.every((c) => /^:?-{2,}:?$/.test(c));
}

function parseAlignments(line: string): Alignment[] {
  return parseTableCells(line).map((c) => {
    if (c.startsWith(":") && c.endsWith(":")) return "center";
    if (c.endsWith(":")) return "right";
    return "left";
  });
}

function parseMarkdown(md: string): MdBlock[] {
  const lines = md.replace(/\r\n/g, "\n").split("\n");
  const blocks: MdBlock[] = [];
  let i = 0;

  while (i < lines.length) {
    const raw = lines[i];
    const line = raw.trim();

    if (!line) {
      i++;
      continue;
    }

    if (line.startsWith("### ")) {
      blocks.push({ type: "h3", text: line.slice(4).trim() });
      i++;
      continue;
    }
    if (line.startsWith("## ")) {
      blocks.push({ type: "h2", text: line.slice(3).trim() });
      i++;
      continue;
    }
    if (line.startsWith("# ")) {
      blocks.push({ type: "h1", text: line.slice(2).trim() });
      i++;
      continue;
    }
    if (line.startsWith("> ")) {
      const qLines: string[] = [];
      while (i < lines.length && lines[i].trim().startsWith("> ")) {
        qLines.push(lines[i].trim().slice(2));
        i++;
      }
      blocks.push({ type: "blockquote", text: qLines.join(" ") });
      continue;
    }

    // GFM Table
    if (line.includes("|") && i + 1 < lines.length && isTableSeparator(lines[i + 1])) {
      const headers = parseTableCells(line);
      const aligns = parseAlignments(lines[i + 1]);
      i += 2;
      const rows: string[][] = [];
      while (i < lines.length && lines[i].trim().includes("|") && lines[i].trim().length > 0) {
        rows.push(parseTableCells(lines[i]));
        i++;
      }
      blocks.push({ type: "table", headers, aligns, rows });
      continue;
    }

    // Checklist (- [x] / - [ ])
    if (/^- \[[ xX]\] /.test(line)) {
      const items: Array<{ checked: boolean; text: string }> = [];
      while (i < lines.length && /^- \[[ xX]\] /.test(lines[i].trim())) {
        const cur = lines[i].trim();
        items.push({
          checked: cur[3].toLowerCase() === "x",
          text: cur.slice(6).trim(),
        });
        i++;
      }
      blocks.push({ type: "checklist", items });
      continue;
    }

    // Bullet list
    if (line.startsWith("- ") || line.startsWith("* ")) {
      const items: string[] = [];
      while (
        i < lines.length &&
        (lines[i].trim().startsWith("- ") || lines[i].trim().startsWith("* "))
      ) {
        items.push(lines[i].trim().slice(2).trim());
        i++;
      }
      blocks.push({ type: "list", items });
      continue;
    }

    // Paragraph
    const pLines: string[] = [];
    while (
      i < lines.length &&
      lines[i].trim().length > 0 &&
      !lines[i].trim().startsWith("#") &&
      !lines[i].trim().startsWith("> ") &&
      !lines[i].trim().startsWith("- ") &&
      !lines[i].trim().startsWith("* ") &&
      !(lines[i].trim().includes("|") && i + 1 < lines.length && isTableSeparator(lines[i + 1]))
    ) {
      pLines.push(lines[i].trim());
      i++;
    }
    blocks.push({ type: "paragraph", text: pLines.join(" ") });
  }

  return blocks;
}

function renderInline(text: string): React.ReactNode[] {
  // Tokenize `code`, **bold**, and _italic_ safely without HTML injection
  const tokenRe = /(`[^`]+`|\*\*[^*]+\*\*|_[^_]+_)/g;
  const parts = text.split(tokenRe);
  return parts.map((part, idx) => {
    if (part.startsWith("`") && part.endsWith("`") && part.length >= 2) {
      return (
        <code key={idx} className="md-inline-code">
          {part.slice(1, -1)}
        </code>
      );
    }
    if (part.startsWith("**") && part.endsWith("**") && part.length >= 4) {
      const inner = part.slice(2, -2);
      if (inner === "PASS") {
        return (
          <span key={idx} className="pill pill-pass">
            <span className="status-dot pass" />
            PASS
          </span>
        );
      }
      if (inner === "WARN") {
        return (
          <span key={idx} className="pill pill-warn">
            <span className="status-dot warn" />
            WARN
          </span>
        );
      }
      if (inner === "FAIL") {
        return (
          <span key={idx} className="pill pill-fail">
            <span className="status-dot fail" />
            FAIL
          </span>
        );
      }
      return <strong key={idx}>{inner}</strong>;
    }
    if (part.startsWith("_") && part.endsWith("_") && part.length >= 2) {
      return <em key={idx}>{part.slice(1, -1)}</em>;
    }
    return <React.Fragment key={idx}>{part}</React.Fragment>;
  });
}

export const ReportModal: React.FC<ReportModalProps> = ({
  baseRef,
  headRef,
  initialFormat,
  onClose,
}) => {
  const [format, setFormat] = useState<ReportFormat>(initialFormat);
  const [viewMode, setViewMode] = useState<"rendered" | "raw">("rendered");
  const [content, setContent] = useState<string>("");
  const [loading, setLoading] = useState(true);
  const [copied, setCopied] = useState(false);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setCopied(false);
    fetchReportMarkdown(baseRef, headRef, format)
      .then((md) => {
        if (!cancelled) setContent(md);
      })
      .catch(() => {
        if (!cancelled) setContent("Unable to load report.");
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [baseRef, headRef, format]);

  useEffect(() => {
    const onEsc = (e: KeyboardEvent) => {
      if (e.key === "Escape") onClose();
    };
    window.addEventListener("keydown", onEsc);
    return () => window.removeEventListener("keydown", onEsc);
  }, [onClose]);

  const blocks = useMemo(() => parseMarkdown(content), [content]);

  const handleCopy = () => {
    navigator.clipboard?.writeText(content);
    setCopied(true);
    setTimeout(() => setCopied(false), 1800);
  };

  const handleDownload = () => {
    const blob = new Blob([content], { type: "text/markdown;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const a = document.createElement("a");
    a.href = url;
    a.download =
      format === "fsae_design"
        ? `talos-fsae-design-${baseRef}-to-${headRef}.md`.replace(/[^a-zA-Z0-9._-]/g, "_")
        : `talos-review-${baseRef}-to-${headRef}.md`.replace(/[^a-zA-Z0-9._-]/g, "_");
    a.click();
    URL.revokeObjectURL(url);
  };

  return (
    <div className="modal-backdrop" onClick={onClose}>
      <div className="modal-sheet" onClick={(e) => e.stopPropagation()} role="dialog" aria-modal="true">
        <div className="section-panel-head">
          <div style={{ display: "inline-flex", alignItems: "center", gap: 10, flexWrap: "wrap" }}>
            <div className="cad-seg-bar" role="tablist" aria-label="Report format">
              <button
                type="button"
                role="tab"
                aria-selected={format === "markdown"}
                className={`cad-seg-btn ${format === "markdown" ? "is-active" : ""}`}
                onClick={() => setFormat("markdown")}
              >
                Engineering Review Report
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={format === "fsae_design"}
                className={`cad-seg-btn ${format === "fsae_design" ? "is-active" : ""}`}
                onClick={() => setFormat("fsae_design")}
              >
                Formula Student Design Justification
              </button>
            </div>

            <div className="cad-seg-bar" role="tablist" aria-label="View mode">
              <button
                type="button"
                className={`cad-seg-btn ${viewMode === "rendered" ? "is-active" : ""}`}
                onClick={() => setViewMode("rendered")}
              >
                Rendered
              </button>
              <button
                type="button"
                className={`cad-seg-btn ${viewMode === "raw" ? "is-active" : ""}`}
                onClick={() => setViewMode("raw")}
              >
                Markdown
              </button>
            </div>
          </div>

          <div style={{ display: "inline-flex", alignItems: "center", gap: 6 }}>
            <button type="button" className="btn btn-sm" onClick={handleDownload}>
              Download .md
            </button>
            <button type="button" className="btn btn-sm btn-primary" onClick={handleCopy}>
              {copied ? "Copied" : "Copy"}
            </button>
            <button type="button" className="btn btn-sm" onClick={onClose}>
              Close
            </button>
          </div>
        </div>

        <div className="modal-body-scroll">
          {loading ? (
            <div className="md-doc" style={{ display: "flex", flexDirection: "column", gap: 12 }}>
              <div style={{ display: "inline-flex", alignItems: "center", gap: 8, color: "var(--ink-secondary)" }}>
                <span className="spinner" />
                <span>Generating provenance-backed engineering report…</span>
              </div>
              <span className="skeleton" style={{ height: 26, width: "65%" }} />
              <span className="skeleton" style={{ height: 14, width: "92%" }} />
              <span className="skeleton" style={{ height: 14, width: "84%" }} />
              <span className="skeleton" style={{ height: 120, width: "100%", marginTop: 8 }} />
            </div>
          ) : viewMode === "raw" ? (
            <pre className="modal-pre">{content}</pre>
          ) : (
            <article className="md-doc">
              {blocks.map((b, idx) => {
                if (b.type === "h1") return <h1 key={idx}>{renderInline(b.text)}</h1>;
                if (b.type === "h2") return <h2 key={idx}>{renderInline(b.text)}</h2>;
                if (b.type === "h3") return <h3 key={idx}>{renderInline(b.text)}</h3>;
                if (b.type === "blockquote") {
                  return <blockquote key={idx}>{renderInline(b.text)}</blockquote>;
                }
                if (b.type === "paragraph") {
                  return <p key={idx}>{renderInline(b.text)}</p>;
                }
                if (b.type === "list") {
                  return (
                    <ul key={idx}>
                      {b.items.map((it, j) => (
                        <li key={j}>{renderInline(it)}</li>
                      ))}
                    </ul>
                  );
                }
                if (b.type === "checklist") {
                  return (
                    <ul key={idx} className="md-checklist">
                      {b.items.map((it, j) => (
                        <li key={j} className="md-check-item">
                          <span className="md-check-icon" aria-hidden="true">
                            {it.checked ? (
                              <svg width="11" height="11" viewBox="0 0 16 16" fill="none">
                                <path
                                  d="M3.5 8.5 6.5 11.5 12.5 4.5"
                                  stroke="currentColor"
                                  strokeWidth="2"
                                  strokeLinecap="round"
                                  strokeLinejoin="round"
                                />
                              </svg>
                            ) : null}
                          </span>
                          <span>{renderInline(it.text)}</span>
                        </li>
                      ))}
                    </ul>
                  );
                }
                if (b.type === "table") {
                  return (
                    <div key={idx} className="md-table-wrap">
                      <table className="md-table">
                        <thead>
                          <tr>
                            {b.headers.map((h, ci) => (
                              <th
                                key={ci}
                                style={{ textAlign: b.aligns[ci] ?? "left" }}
                              >
                                {renderInline(h)}
                              </th>
                            ))}
                          </tr>
                        </thead>
                        <tbody>
                          {b.rows.map((row, ri) => (
                            <tr key={ri}>
                              {row.map((cell, ci) => (
                                <td
                                  key={ci}
                                  style={{ textAlign: b.aligns[ci] ?? "left" }}
                                >
                                  {renderInline(cell)}
                                </td>
                              ))}
                            </tr>
                          ))}
                        </tbody>
                      </table>
                    </div>
                  );
                }
                return null;
              })}
            </article>
          )}
        </div>
      </div>
    </div>
  );
};
