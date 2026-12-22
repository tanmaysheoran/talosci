import React from "react";
import { usePlugin, usePlugins } from "../../app/PluginsContext";
import { GateSummaryStatus } from "../../components/diff/GateStatus";
import type { ReportFormat } from "../../components/diff/ReportModal";
import { PluginBoundary } from "../../components/ui/PluginBoundary";
import { parseAuthor } from "../../core/author";
import type { EnrichedDiffPayload, MeshGeomDiff, MetricDelta } from "../../types";

export interface ReviewSummaryProps {
  diff: EnrichedDiffPayload;
  activeMeshDiff: MeshGeomDiff | null;
  paramCount: number;
  reportFormats: readonly ReportFormat[];
  loading: boolean;
  onOpenReport: (format: ReportFormat) => void;
  onJump: (target: "params" | "gates" | "meshes" | "circuits") => void;
}

function fmtSigned(v: number | null | undefined, digits = 3, unit = ""): string {
  if (v === null || v === undefined) return "—";
  const sign = v > 0 ? "+" : "";
  return `${sign}${v.toFixed(digits)}${unit}`;
}

function MetricCell({
  label,
  metric,
  digits = 3,
  higherIsBetter = true,
  suffix = "",
}: {
  label: string;
  metric: MetricDelta | null | undefined;
  digits?: number;
  higherIsBetter?: boolean | null;
  suffix?: string;
}) {
  const headStr =
    metric?.head !== null && metric?.head !== undefined
      ? `${metric.head.toFixed(digits)}${suffix}`
      : "—";
  const baseStr =
    metric?.base !== null && metric?.base !== undefined
      ? `${metric.base.toFixed(digits)}${suffix}`
      : null;
  const d = metric?.delta ?? null;
  let cls = "delta-neutral";
  if (d !== null && Math.abs(d) > 1e-6 && higherIsBetter !== null) {
    cls = (higherIsBetter ? d > 0 : d < 0) ? "delta-good" : "delta-bad";
  }
  const pct =
    metric?.pct !== null && metric?.pct !== undefined
      ? ` (${metric.pct >= 0 ? "+" : ""}${metric.pct.toFixed(1)}%)`
      : "";

  return (
    <div className="metric-cell">
      <div className="metric-label">{label}</div>
      <div className="metric-value">{headStr}</div>
      <div className="metric-delta">
        <span className={cls}>
          {fmtSigned(d, digits, suffix)}
          {pct}
        </span>
      </div>
      {baseStr !== null && <div className="metric-base">was {baseStr}</div>}
    </div>
  );
}

export const ReviewSummary: React.FC<ReviewSummaryProps> = ({
  diff,
  activeMeshDiff,
  paramCount,
  reportFormats,
  loading,
  onOpenReport,
  onJump,
}) => {
  const { installed } = usePlugins();
  const { CircuitsBand } = usePlugin("lapsim");
  const { AeroMetrics } = usePlugin("motorsport");
  const allChips: Array<{
    id: "params" | "gates" | "meshes" | "circuits";
    label: string;
    count: number;
  }> = [
    { id: "params", label: "Parameters", count: paramCount },
    { id: "gates", label: "Gates", count: diff.gates.length },
    { id: "meshes", label: "Meshes", count: diff.mesh_paths.length },
    { id: "circuits", label: "Circuits", count: CircuitsBand ? diff.circuits?.length ?? 0 : 0 },
  ];
  const chips = allChips.filter((c) => c.count > 0);

  return (
    <header className={`review-summary surface-updatable ${loading ? "is-loading" : ""}`}>
      <div className="review-summary-top">
        <div className="review-summary-info">
          <div className="inspector-commit-msg">{diff.head_snapshot.snapshot.message}</div>
          <div className="inspector-provenance">
            {diff.base_snapshot.id.slice(0, 8)} → {diff.head_snapshot.id.slice(0, 8)} ·{" "}
            {(() => {
              const author = parseAuthor(diff.head_snapshot.snapshot.author);
              return (
                <span title={author.email ?? undefined}>{author.name}</span>
              );
            })()}{" "}
            ({diff.head_snapshot.snapshot.actor_type})
          </div>
          {chips.length > 0 && (
            <nav className="review-jump-chips" aria-label="Jump to review section">
              {chips.map((chip) => (
                <button
                  key={chip.id}
                  type="button"
                  className="jump-chip"
                  onClick={() => onJump(chip.id)}
                >
                  <span>{chip.label}</span>
                  <span className="jump-chip-count">{chip.count}</span>
                </button>
              ))}
            </nav>
          )}
        </div>

        <div className="review-summary-actions">
          <span className="gate-summary">
            Gates <GateSummaryStatus summary={diff.gate_summary} />
          </span>
          <div className="review-summary-buttons">
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => onOpenReport("markdown")}
            >
              PR Report
            </button>
            {reportFormats.includes("fsae_design") && (
              <button
                type="button"
                className="btn btn-sm"
                onClick={() => onOpenReport("fsae_design")}
              >
                FSAE Brief
              </button>
            )}
          </div>
        </div>
      </div>

      <div className="kpi-strip">
        {(installed.has("lapsim") || diff.weighted_lap_time_s) && (
          <MetricCell
            label="Weighted lap"
            metric={diff.weighted_lap_time_s}
            digits={3}
            higherIsBetter={false}
            suffix=" s"
          />
        )}
        {AeroMetrics && (
          <PluginBoundary name="aero metrics">
            <AeroMetrics diff={diff} />
          </PluginBoundary>
        )}
        <div className="metric-cell">
          <div className="metric-label">Max Hausdorff</div>
          <div className="metric-value">
            {activeMeshDiff ? `${activeMeshDiff.max_dev_mm.toFixed(2)} mm` : "—"}
          </div>
          <div className="metric-delta">
            {activeMeshDiff
              ? `p95 ${activeMeshDiff.p95_dev_mm.toFixed(2)} mm`
              : "No deviation result"}
          </div>
        </div>
      </div>
    </header>
  );
};
