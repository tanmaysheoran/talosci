import { useEffect, useState } from "react";
import { GLB_LIMIT, isGlb, type FormatReport } from "../../core/formatPreview";
import type { FileDescriptorResource, ViewerProps } from "../../core/registry";
import { EngineeringPreview, type Preview } from "./EngineeringPreview";
import { PreviewFailure } from "./PreviewFailure";
import "./engineering.css";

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

export default function EngineeringViewer({ client, repo, resource: { report }, theme }: ViewerProps<FileDescriptorResource>) {
  const [result, setResult] = useState<{ preview?: Preview; error?: string }>({});
  const [attempt, setAttempt] = useState(0);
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
      : result.error ? <PreviewFailure report={report} message={result.error} onRetry={() => setAttempt((value) => value + 1)} />
        : <p className="file-content" role="status">Loading engineering scene…</p>}
    <Inspection report={report} />
  </section>;
}
