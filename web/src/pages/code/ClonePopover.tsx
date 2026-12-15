import React, { useEffect, useRef, useState } from "react";
import { copyText } from "../../core/clipboard";

export interface ClonePopoverProps {
  repo: string;
  canWrite: boolean;
}

export const ClonePopover: React.FC<ClonePopoverProps> = ({ repo, canWrite }) => {
  const [open, setOpen] = useState(false);
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    if (!open) return;
    function onPointerDown(event: PointerEvent) {
      if (rootRef.current && !rootRef.current.contains(event.target as Node)) {
        setOpen(false);
      }
    }
    function onKeyDown(event: KeyboardEvent) {
      if (event.key === "Escape") setOpen(false);
    }
    window.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("keydown", onKeyDown);
    return () => {
      window.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [open]);

  const origin =
    typeof window !== "undefined" ? window.location.origin : "https://talos.example.com";
  const repoUrl = `${origin}/${encodeURIComponent(repo)}`;
  const cloneCmds = `talos login ${origin}\ntalos clone ${repoUrl}`;
  const workflowCmds = [
    'talos config --global user.name "Your Name"',
    'talos config --global user.email "you@example.com"',
    "talos add .",
    'talos commit -m "Describe change"',
    "talos push",
  ].join("\n");

  async function handleCopy(key: string, text: string) {
    try {
      await copyText(text);
      setCopiedKey(key);
      window.setTimeout(() => {
        setCopiedKey((prev) => (prev === key ? null : prev));
      }, 1800);
    } catch {
      // ignore clipboard denial
    }
  }

  return (
    <div ref={rootRef} className="clone-popover-wrap">
      <button
        type="button"
        className="btn btn-sm"
        aria-expanded={open}
        aria-haspopup="dialog"
        onClick={() => setOpen((v) => !v)}
      >
        Clone
      </button>

      {open && (
        <div className="clone-popover" role="dialog" aria-label="Clone repository">
          <div className="clone-popover-head">
            <span>Clone with Talos CLI</span>
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => void handleCopy("clone", cloneCmds)}
            >
              {copiedKey === "clone" ? "Copied" : "Copy"}
            </button>
          </div>
          <pre className="clone-code mono">{cloneCmds}</pre>

          {!canWrite && (
            <p className="clone-note">
              You have read-only access to this project; pushing changes requires write access.
            </p>
          )}

          <details className="clone-then">
            <summary>Then configure identity and push</summary>
            <div className="clone-then-body">
              <div className="clone-popover-head">
                <span>Commit &amp; push workflow</span>
                <button
                  type="button"
                  className="btn btn-sm"
                  onClick={() => void handleCopy("then", workflowCmds)}
                >
                  {copiedKey === "then" ? "Copied" : "Copy"}
                </button>
              </div>
              <pre className="clone-code mono">{workflowCmds}</pre>
            </div>
          </details>
        </div>
      )}
    </div>
  );
};
