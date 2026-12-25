import { useEffect, useId, useMemo, useRef, useState } from "react";
import { GLB_LIMIT, isGlb, type FormatReport, type FormatScene, type SceneField, type ScenePart } from "../../core/formatPreview";
import type { FileDescriptorResource, ViewerProps } from "../../core/registry";
import type { ThemeSpec } from "../../themes";
import { previewImageUrl } from "./images";
import { faceSamples, fieldRange, sceneMetrics } from "./sceneGeometry";
import { SceneViewport } from "./SceneViewport";
import "./engineering.css";

type Preview = { scene?: FormatScene; glb?: ArrayBuffer };
const SAMPLE_FORMAT = new Intl.NumberFormat(undefined, { maximumSignificantDigits: 7 });
const SCIENTIFIC_FORMAT = new Intl.NumberFormat(undefined, { notation: "scientific", maximumSignificantDigits: 7 });
const DIMENSION_FORMAT = new Intl.NumberFormat(undefined, { maximumSignificantDigits: 4 });
const LINKED_GLB_PATH = /\.(?:blend\d*|ma|mb|cdb|fcstd|sld(?:prt|asm|drw)|f3[dz]|p21)$/i;

function Inspection({ report }: { report: FormatReport }) {
  const {
    format_id: format, format_version: version, path, reader, confidence, status, units, size_bytes: size,
    candidates, warnings, references, metadata,
  } = report;
  return <details className="engineering-inspection">
    <summary>File inspection</summary>
    <dl className="engineering-properties">
      <dt>Format</dt><dd>{format ?? (isGlb(path) ? "GLB" : "Unconfirmed")}{version ? ` · ${version}` : ""}</dd>
      <dt>Inspection</dt><dd>{confidence} · {status}</dd>
      <dt>File size</dt><dd>{size.toLocaleString()} bytes</dd>
      {reader && <><dt>Reader</dt><dd>{reader.id} · v{reader.version} · {reader.provider}</dd></>}
      {units.length && <><dt>Length unit</dt><dd>{units.length}</dd></>}
      {!format && candidates.length > 0 && <><dt>Candidates</dt><dd>{candidates.join(", ")}</dd></>}
    </dl>
    {warnings.length > 0 && <ul>{warnings.map(({ code, message }, index) => <li key={index}>{message} ({code})</li>)}</ul>}
    {references.length > 0 && <ul aria-label="Source references">{references.map(({ role, name, state, path }, index) =>
      <li key={index}>{role}: {path ?? name} · {state}</li>)}</ul>}
    {Object.keys(metadata).length > 0 && <pre className="engineering-metadata">{JSON.stringify(metadata, null, 2)}</pre>}
  </details>;
}

function EmbeddedImage({ base64 }: { base64: string }) {
  const [image, setImage] = useState<{ url?: string; error?: string }>({});
  useEffect(() => {
    let url: string;
    try {
      url = previewImageUrl(base64);
      setImage({ url });
    } catch {
      setImage({ error: "The embedded PNG is invalid or exceeds the image limit." });
      return;
    }
    return () => URL.revokeObjectURL(url);
  }, [base64]);
  if (image.error) return <p role="alert">{image.error}</p>;
  return image.url ? <img className="snapshot-image engineering-image" src={image.url} alt="Embedded snapshot preview"
    onError={() => setImage({ error: "The embedded PNG could not be decoded." })} /> : null;
}

function fieldName(field: SceneField): string {
  return [field.name, field.component, field.frame, field.association, field.unit].filter(Boolean).join(" · ");
}

function formatSample(value: number | null): string {
  if (value === null) return "No data";
  const magnitude = Math.abs(value);
  return (magnitude >= 1e7 || (magnitude > 0 && magnitude < 1e-4) ? SCIENTIFIC_FORMAT : SAMPLE_FORMAT).format(value);
}

function FieldLegend({ field, scene, face }: { field: SceneField; scene: FormatScene; face: number | null }) {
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

function PartProperties({ part }: { part: ScenePart }) {
  return <dl className="engineering-properties" aria-label="Selected part properties">
    <dt>Source ID</dt><dd>{part.id}</dd>
    <dt>Material</dt><dd>{part.material ?? "Unspecified"}</dd>
    {part.triangle_count > 0 && <><dt>Triangles</dt><dd>{part.triangle_count.toLocaleString()}</dd></>}
    {Object.entries(part.properties ?? {}).map(([key, value]) => <div key={key}>
      <dt>{key}</dt><dd>{value === null ? "Unspecified" : String(value)}</dd>
    </div>)}
  </dl>;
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

function EngineeringPreview({ preview: { scene, glb }, theme }: { preview: Preview; theme: ThemeSpec }) {
  const partLabel = useId();
  const displayLabel = useId();
  const focusPartRef = useRef<((partIndex: number) => void) | null>(null);
  const [glbParts, setGlbParts] = useState<ScenePart[]>([]);
  const [partIndex, setPartIndex] = useState(-1);
  const [face, setFace] = useState<number | null>(null);
  const [mode, setMode] = useState("original");
  const [wireframe, setWireframe] = useState(false);
  const [isolate, setIsolate] = useState(false);
  const parts = glb ? glbParts : scene?.objects ?? [];
  const hasOriginal = Boolean(glb || scene?.geometry?.vertex_colors);
  const fields = glb ? [] : scene?.fields ?? [];
  const field = mode.startsWith("field-") ? fields[Number(mode.slice(6))] : undefined;
  const part = parts[partIndex];
  const canTargetPart = Boolean(part && (glb || part.triangle_count > 0));
  const display = useMemo(
    () => ({ part: partIndex, field, original: mode === "original", wireframe, isolate }),
    [partIndex, field, mode, wireframe, isolate],
  );
  const select = (index: number, hit: number | null) => {
    setPartIndex(index);
    if (index < 0) setIsolate(false);
    setFace(hit ?? (!glb && parts[index]?.triangle_count ? parts[index].first_triangle : null));
  };

  return <>
    <div className="engineering-layout">
      {scene?.geometry || glb
        ? <SceneViewport scene={scene} glb={glb} display={display} focusPartRef={focusPartRef} theme={theme}
          onSelect={select} onParts={setGlbParts} />
        : scene?.image_png ? <EmbeddedImage base64={scene.image_png} /> : null}
      <aside className="engineering-inspector" aria-label="Scene inspector">
        <h3>{glb || scene?.geometry ? "Scene inspector" : "Embedded image"}</h3>
        <dl className="engineering-properties">
          <dt>Length unit</dt><dd>{scene?.units ?? (glb ? "m" : "Unspecified")}</dd>
          <dt>Source</dt><dd>{scene?.provenance ?? "GLB snapshot file"}</dd>
        </dl>
        {scene?.geometry && <ModelStats scene={scene} />}
        {(glb || scene?.geometry) && <div className="engineering-actions" role="group" aria-label="View controls">
          <button type="button" className="btn btn-sm" aria-pressed={wireframe}
            onClick={() => setWireframe((value) => !value)}>Wireframe</button>
          {canTargetPart && parts.length > 1 && <button type="button" className="btn btn-sm" aria-pressed={isolate}
            onClick={() => setIsolate((value) => !value)}>Isolate part</button>}
          {canTargetPart && <button type="button" className="btn btn-sm"
            onClick={() => focusPartRef.current?.(partIndex)}>Focus part</button>}
        </div>}
        {parts.length > 0 && <label><span id={partLabel}>Part</span>
          <select aria-labelledby={partLabel} className="ref-select" value={partIndex}
            onChange={(event) => select(Number(event.target.value), null)}>
            <option value={-1}>All parts</option>
            {parts.map((item, index) => <option key={item.id} value={index}>{item.name}</option>)}
          </select>
        </label>}
        {part && <PartProperties part={part} />}
        {(hasOriginal || fields.length > 0) && <label><span id={displayLabel}>Surface display</span>
          <select aria-labelledby={displayLabel} className="ref-select" value={mode} onChange={(event) => setMode(event.target.value)}>
            <option value="original">{glb ? "Original materials" : hasOriginal ? "Original colors" : "Surface"}</option>
            {hasOriginal && <option value="neutral">Neutral</option>}
            {fields.map((item, index) => <option key={index} value={`field-${index}`}>{fieldName(item)}</option>)}
          </select>
        </label>}
        {field && scene && <FieldLegend field={field} scene={scene} face={face} />}
      </aside>
    </div>
    {Boolean(scene?.warnings.length) && <ul className="engineering-warnings" aria-label="Scene limitations">
      {scene!.warnings.map((warning, index) => <li key={index}>{warning}</li>)}
    </ul>}
  </>;
}

export default function EngineeringViewer({ client, repo, resource: { report }, theme }: ViewerProps<FileDescriptorResource>) {
  const [result, setResult] = useState<{ preview?: Preview; error?: string }>({});
  const [attempt, setAttempt] = useState(0);
  const canLinkNativeGlb = LINKED_GLB_PATH.test(report.path);
  useEffect(() => {
    const controller = new AbortController();
    const { signal } = controller;
    setResult({});
    const load = async (): Promise<Preview> => {
      if (isGlb(report.path)) {
        if (!client.glb) throw new Error("The GLB preview is unavailable.");
        if (report.size_bytes > GLB_LIMIT) throw new Error("The GLB exceeds the preview download limit.");
        return { glb: await client.glb(repo, report.snapshot, report.path, signal) };
      }
      if (!client.formatScene) throw new Error("This server does not offer engineering scenes.");
      const scene = await client.formatScene(repo, report, signal);
      if (!scene.glb_path) return { scene };
      if (!client.glb) throw new Error("The source-bound GLB preview is unavailable.");
      return { scene, glb: await client.glb(repo, report.snapshot, scene.glb_path, signal) };
    };
    void load().then(
      (preview) => { if (!signal.aborted) setResult({ preview }); },
      (error: unknown) => { if (!signal.aborted) setResult({ error: error instanceof Error ? error.message : String(error) }); },
    );
    return () => controller.abort();
  }, [client, repo, report, attempt]);

  return <section className="engineering-preview" aria-label="Engineering preview">
    {result.preview ? <EngineeringPreview key={`${report.snapshot}:${report.path}:${attempt}`} preview={result.preview} theme={theme} />
      : <div className="file-content">
        <p role={result.error ? "alert" : "status"}>{result.error ?? "Loading engineering scene…"}</p>
        {result.error && canLinkNativeGlb && <div className="engineering-preview-help">
          <p>For eligible formats, commit a separate JSON descriptor named <code>{report.path}.talos-preview.json</code>
            beside the source. It points to a GLB in the same snapshot and pins both files by content hash.
            A linked GLB is interactive geometry; an embedded image remains a static preview.</p>
          <p>Descriptor example</p>
          <pre>{'{"schema":"talos.preview-link.v1","source_hash":"…","glb_path":"…","glb_hash":"…"}'}</pre>
          <a href="https://docs.talosci.com/modelling/models-and-formats/#link-an-export-or-result" target="_blank" rel="noreferrer">
            Read the linked GLB guide
          </a>
        </div>}
        {result.error && <button type="button" className="btn btn-sm" onClick={() => setAttempt((value) => value + 1)}>Retry preview</button>}
      </div>}
    <Inspection report={report} />
  </section>;
}
