import { useMemo } from "react";
import type { FormatScene, SceneField, ScenePart } from "../../core/formatPreview";
import { partFacts } from "./partActions";
import { faceSamples, fieldRange, sceneMetrics } from "./sceneGeometry";

const SAMPLE_FORMAT = new Intl.NumberFormat(undefined, { maximumSignificantDigits: 7 });
const SCIENTIFIC_FORMAT = new Intl.NumberFormat(undefined, { notation: "scientific", maximumSignificantDigits: 7 });
const DIMENSION_FORMAT = new Intl.NumberFormat(undefined, { maximumSignificantDigits: 4 });

export function fieldName(field: SceneField): string {
  return [field.name, field.component, field.frame, field.association, field.unit].filter(Boolean).join(" · ");
}

function formatSample(value: number | null): string {
  if (value === null) return "No data";
  const magnitude = Math.abs(value);
  return (magnitude >= 1e7 || (magnitude > 0 && magnitude < 1e-4) ? SCIENTIFIC_FORMAT : SAMPLE_FORMAT).format(value);
}

export function FieldLegend({ field, scene, face }: { field: SceneField; scene: FormatScene; face: number | null }) {
  const range = useMemo(() => fieldRange(field), [field]);
  const samples = scene.geometry && face !== null ? faceSamples(scene.geometry, field, face) : [];
  const sampleUnit = field.unit && samples.some((sample) => sample !== null) ? ` ${field.unit}` : "";
  return <section className="engineering-legend" aria-label="Field legend">
    <h4>{fieldName(field)}</h4>
    {range ? <>
      <div className={range[0] === range[1] ? "engineering-scale engineering-scale--constant" : "engineering-scale"} aria-hidden="true" />
      <div className="engineering-scale-range"><span>{formatSample(range[0])}</span><span>{formatSample(range[1])}</span></div>
    </> : <p>No samples available.</p>}
    <p><span className="engineering-missing" aria-hidden="true" /> No data</p>
    <p aria-live="polite">{face === null ? "Select a surface to read its samples."
      : `Triangle ${face + 1} · ${samples.map(formatSample).join(" / ")}${sampleUnit}`}</p>
  </section>;
}

export function PartProperties({ parts, chosen }: { parts: readonly ScenePart[]; chosen: readonly number[] }) {
  if (chosen.length > 1) {
    const triangles = chosen.reduce((sum, index) => sum + parts[index].triangle_count, 0);
    return <dl className="engineering-properties" aria-label="Selected part properties">
      <dt>Selected</dt><dd>{chosen.length.toLocaleString()} parts</dd>
      <dt>Triangles</dt><dd>{triangles.toLocaleString()}</dd>
    </dl>;
  }
  const part = parts[chosen[0]];
  return <>
    <h3>{part.name}</h3>
    <dl className="engineering-properties" aria-label="Selected part properties">
      {partFacts(part, (count) => count.toLocaleString()).map(([name, value], index) => <div key={index}><dt>{name}</dt><dd>{value}</dd></div>)}
    </dl>
  </>;
}

function ModelStats({ scene }: { scene: FormatScene }) {
  const metrics = useMemo(() => sceneMetrics(scene), [scene]);
  const dimensions = metrics.size
    ? `${metrics.size.map((extent) => DIMENSION_FORMAT.format(extent)).join(" × ")}${scene.units ? ` ${scene.units}` : ""}`
    : null;
  return <dl className="engineering-properties engineering-stats" aria-label="Model stats">
    <dt>Triangles</dt><dd>{metrics.triangles.toLocaleString()}</dd>
    <dt>Vertices</dt><dd>{metrics.vertices.toLocaleString()}</dd>
    {metrics.parts > 0 && <><dt>Parts</dt><dd>{metrics.parts.toLocaleString()}</dd></>}
    {dimensions && <><dt>Dimensions</dt><dd>{dimensions}</dd></>}
  </dl>;
}

export function SceneFacts({ scene, linked }: { scene: FormatScene | undefined; linked: boolean }) {
  return <section>
    <h3>{linked || scene?.geometry ? "Scene" : "Embedded image"}</h3>
    {scene?.geometry && <ModelStats scene={scene} />}
    <dl className="engineering-properties">
      <dt>Length unit</dt><dd>{scene?.units ?? (linked ? "m" : "Unspecified")}</dd>
      <dt>Source</dt><dd>{scene?.provenance ?? "GLB snapshot file"}</dd>
    </dl>
  </section>;
}
