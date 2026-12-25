import { MAX_PREVIEW_TRIANGLES } from "../../core/binaryPreview";
import { deviceTriangleBudget, type PreviewDetail } from "../../core/previewTiers";
import type { PreviewControl } from "../../core/useMeshPreview";

export type SurfaceColor = "source" | "neutral";

const DETAILS: Array<{ id: PreviewDetail; label: string; title: string }> = [
  { id: "auto", label: "Auto", title: "Add detail until the original is shown or this device's limit is reached" },
  { id: "standard", label: "Standard", title: "Up to 250,000 triangles" },
  { id: "high", label: "High", title: "Up to 1,000,000 triangles" },
  { id: "original", label: "Original", title: "Every triangle, when the model is within the preview limit" },
];

const SURFACE_COLORS: Array<{ id: SurfaceColor; label: string }> = [
  { id: "source", label: "Source colors" },
  { id: "neutral", label: "Neutral" },
];

function Segments<Id extends string>({ label, options, value, onChange }: {
  label: string;
  options: Array<{ id: Id; label: string; title?: string }>;
  value: Id;
  onChange: (id: Id) => void;
}) {
  return (
    <div className="cad-mode-options" role="group" aria-label={label}>
      {options.map((option) => (
        <button
          key={option.id}
          type="button"
          title={option.title}
          className={`cad-seg-btn ${value === option.id ? "is-active" : ""}`}
          aria-pressed={value === option.id}
          onClick={() => onChange(option.id)}
        >
          {option.label}
        </button>
      ))}
    </div>
  );
}

export function PreviewDetailControl({ control }: { control: PreviewControl }) {
  return <Segments label="Preview detail" options={DETAILS} value={control.detail} onChange={control.setDetail} />;
}

export function SurfaceColorControl({ value, onChange }: { value: SurfaceColor; onChange: (value: SurfaceColor) => void }) {
  return <Segments label="Surface color" options={SURFACE_COLORS} value={value} onChange={onChange} />;
}

/** Report loading progress, failed refinements and originals that are too large to show. */
export function PreviewProgress({ control }: { control: PreviewControl }) {
  if (control.refining) return <span className="cad-preview-note">Loading more detail…</span>;
  if (control.error) {
    return (
      <span className="cad-preview-note cad-preview-note--error">
        Could not load more detail: {control.error}{" "}
        <button type="button" className="btn btn-sm" onClick={control.retry}>Retry</button>
      </span>
    );
  }
  if (!control.limited || (control.detail !== "auto" && control.detail !== "original")) return null;
  const deviceLimited = deviceTriangleBudget() < MAX_PREVIEW_TRIANGLES;
  return (
    <span className="cad-preview-note">
      The original exceeds {deviceLimited ? "this device's" : "the"} preview limit
    </span>
  );
}

export function EmptyViewport({ loading, meshPath, error, onRetry }: {
  loading: boolean;
  meshPath?: string;
  error?: string | null;
  onRetry?: () => void;
}) {
  return (
    <div className="cad-empty" role={error ? "alert" : "status"}>
      {loading ? <span className="spinner" aria-hidden="true" /> : (
        <svg viewBox="0 0 24 24" width="24" height="24" fill="none" stroke="currentColor" strokeWidth="1.45" aria-hidden="true">
          <path d="m12 3 8 4.5v9L12 21l-8-4.5v-9L12 3Zm0 9 8-4.5M12 12 4 7.5M12 12v9" strokeLinejoin="round" />
        </svg>
      )}
      <strong>{loading ? "Loading geometry…" : "No mesh preview"}</strong>
      {!loading && <span>
        {error || (meshPath
          ? "This STL could not be decoded for preview."
          : "Select a snapshot with an STL file or run the geometry pipeline.")}
      </span>}
      {!loading && error && onRetry && <button type="button" className="btn btn-sm" onClick={onRetry}>Retry</button>}
    </div>
  );
}
