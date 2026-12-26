import type { ReactNode } from "react";
import type { MeshGeomDiff } from "../../types";
import type { FieldPalette } from "./three/meshGeometry";

function Legend({ label, value, palette, ticks, note }: {
  label: string;
  value: string;
  palette?: FieldPalette;
  ticks: ReactNode[];
  note?: string;
}) {
  return (
    <div className="cad-legend">
      <div className="cad-legend-title">
        <span>{label}</span>
        <span className="mono">{value}</span>
      </div>
      <div className={palette ? `cad-legend-bar cad-legend-bar--${palette}` : "cad-legend-bar"} />
      <div className="cad-legend-ticks">
        {ticks.map((tick, index) => <span key={index}>{tick}</span>)}
      </div>
      {note && <div className="mc-legend-note">{note}</div>}
    </div>
  );
}

function formatLimit(value: number | null): string {
  return value === null ? "—" : value.toFixed(2);
}

export function FieldLegend({ field: { label, unit, min, max }, palette }: {
  field: { label: string; unit: string; min: number | null; max: number | null };
  palette: FieldPalette;
}) {
  const middle = min !== null && max !== null ? [((min + max) * 0.5).toFixed(2)] : [];
  return <Legend label={label} value={unit} palette={palette} ticks={[formatLimit(min), ...middle, formatLimit(max)]} />;
}

export function DeviationLegend({ diff, note }: { diff: MeshGeomDiff; note?: string }) {
  return (
    <Legend
      label="Hausdorff Δ"
      value={`${diff.max_dev_mm.toFixed(2)} mm`}
      ticks={["0.0", `p95 ${diff.p95_dev_mm.toFixed(1)}`, diff.max_dev_mm.toFixed(1)]}
      note={note}
    />
  );
}
