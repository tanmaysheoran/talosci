import { useCallback, useEffect, useRef, useState } from "react";
import { EditorState } from "@codemirror/state";
import { EditorView, keymap, lineNumbers } from "@codemirror/view";
import { defaultKeymap, history, historyKeymap } from "@codemirror/commands";
import { yaml } from "@codemirror/lang-yaml";
import { markdown } from "@codemirror/lang-markdown";
import { parquetReadObjects } from "hyparquet";
import { MarkdownDocument } from "../../components/ui/MarkdownDocument";
import { DeltaBar } from "../../components/diff/ParameterDiffTable";
import { formatPct } from "../../components/diff/parameterDiff";
import { formatScalar, formatSigned, ParameterValue } from "../../components/diff/ParameterValue";
import { humanizeIdentifier, humanizeKeyPath } from "../../core/formatLabel";
import { STLLoader } from "three/examples/jsm/loaders/STLLoader.js";
import { Viewport3D } from "../../components/cad/Viewport3D";
import type { FileResource, ViewerProps } from "../../core/registry";
import { useResource } from "../../core/useResource";
import type { PreviewMeshData } from "../../types";

type Props = ViewerProps<FileResource>;

export function TextViewer({ resource }: Props) {
  return <CodeEditor file={resource.file} path={resource.path} />;
}

export function CodeEditor({ file, path, onChange }: {
  file: FileResource["file"]; path: string; onChange?: (value: string, dirty: boolean) => void;
}) {
  const parent = useRef<HTMLDivElement>(null);
  const change = useRef(onChange);
  change.current = onChange;
  const editable = Boolean(onChange);
  useEffect(() => {
    let active = true;
    let editor: EditorView | undefined;
    void file.data.text().then((text) => {
      if (!active || !parent.current) return;
      editor = new EditorView({
        parent: parent.current,
        doc: text,
        extensions: [
          EditorState.readOnly.of(!editable), EditorView.editable.of(editable),
          keymap.of([...defaultKeymap, ...historyKeymap]),
          history(), lineNumbers(),
          EditorView.contentAttributes.of({ "aria-label": path, tabindex: "0" }),
          EditorView.updateListener.of((update) => {
            if (update.docChanged) {
              const value = update.state.doc.toString();
              change.current?.(value, value !== text.replace(/\r\n?/g, "\n"));
            }
          }),
          file.kind === "yaml" ? yaml() : file.kind === "markdown" ? markdown() : [],
        ],
      });
    });
    return () => { active = false; editor?.destroy(); };
  }, [file, path, editable]);
  return <div className="code-editor" ref={parent} />;
}

export function MarkdownViewer({ resource }: Props) {
  const load = useCallback(() => resource.file.data.text(), [resource.file]);
  const { data, error } = useResource(load);
  if (error) return <p role="alert">{error}</p>;
  return <MarkdownDocument source={data ?? ""} />;
}

export function ImageViewer({ resource }: Props) {
  const [url, setUrl] = useState("");
  useEffect(() => {
    const location = URL.createObjectURL(resource.file.data);
    setUrl(location);
    return () => URL.revokeObjectURL(location);
  }, [resource.file]);
  return url ? <img className="snapshot-image" src={url} alt={resource.path} /> : null;
}

export function BinaryViewer({ resource }: Props) {
  function download() {
    const url = URL.createObjectURL(resource.file.data);
    const link = document.createElement("a");
    link.href = url;
    link.download = resource.path.split("/").pop()!;
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  }
  return <div className="file-content"><p>{resource.file.data.size.toLocaleString()} bytes</p>
    <button type="button" className="btn" onClick={download}>Download snapshot file</button></div>;
}

export function StlViewer({ client, repo, theme, resource }: Props) {
  const { rev, path, file } = resource;
  const load = useCallback(async (): Promise<PreviewMeshData> => {
    const preview = await client.meshPreview(repo, rev, path);
    if (preview) return preview;
    const geometry = new STLLoader().parse(await file.data.arrayBuffer());
    try {
      const vertices = geometry.getAttribute("position").count;
      geometry.computeBoundingBox();
      return {
        positions: Array.from(geometry.getAttribute("position").array),
        normals: Array.from(geometry.getAttribute("normal").array),
        indices: Array.from({ length: vertices }, (_, i) => i),
        vertex_count: vertices,
        preview_triangle_count: vertices / 3,
        original_triangle_count: vertices / 3,
        decimated: false,
        bbox_min: geometry.boundingBox!.min.toArray(),
        bbox_max: geometry.boundingBox!.max.toArray(),
      };
    } finally {
      geometry.dispose();
    }
  }, [client, repo, rev, path, file]);
  const { data, loading, error } = useResource(load);
  const [expanded, setExpanded] = useState(false);
  if (error) return <p className="file-content" role="alert">{error}</p>;
  return <div className="file-viewport"><Viewport3D baseMesh={null} headMesh={data} meshDiff={null} geometryCheck={null}
    meshPath={path} baseLabel="" headLabel={rev.slice(0, 10)} loading={loading} expanded={expanded}
    onToggleExpand={() => setExpanded(!expanded)} theme={theme} /></div>;
}

export function ModelViewer(props: Props) {
  const { client, repo, theme, resource } = props;
  const { rev, path, file } = resource;
  const load = useCallback(async () => {
    const { loadModel } = await import("./modelGeometry");
    return loadModel(client, repo, { rev, path, file });
  }, [client, repo, rev, path, file]);
  const { data, loading, error } = useResource(load);
  const [expanded, setExpanded] = useState(false);
  if (error) return <><p className="file-content" role="alert">{error} You can still download the original file.</p><BinaryViewer {...props} /></>;
  return <><div className="file-viewport"><Viewport3D baseMesh={null} headMesh={data?.mesh ?? null} meshDiff={null} geometryCheck={null}
    meshPath={path} baseLabel="" headLabel={rev.slice(0, 10)} loading={loading} expanded={expanded}
    onToggleExpand={() => setExpanded(!expanded)} theme={theme} /></div>
    {data && <p className="file-content">Surface preview only. Units are not read from this file: viewport “mm” readouts are file
      units{data.scale !== 1 && ` × ${data.scale.toLocaleString(undefined, { maximumSignificantDigits: 3 })}`}.</p>}</>;
}

export function YamlDiffViewer({ client, repo, resource }: Props) {
  const [draft, setDraft] = useState("main");
  const [base, setBase] = useState("main");
  const { path, rev } = resource;
  const load = useCallback(async () => (await client.diff(repo, base, rev)).files
    .find((file) => file.path === path)?.param_diffs ?? [], [client, repo, base, rev, path]);
  const { data, error, loading } = useResource(load);
  return (
    <div className="file-content">
      <form className="ref-form" onSubmit={(event) => { event.preventDefault(); setBase(draft.trim()); }}>
        <label>Compare against <input value={draft} onChange={(event) => setDraft(event.target.value)} required /></label>
        <button type="submit" className="btn">Compare</button>
      </form>
      {data?.length ? (
        <div className="table-scroll table-scroll--fit">
          <table className="data-table data-table--fit">
            <thead>
              <tr>
                <th>Parameter</th>
                <th className="right">Base</th>
                <th className="right">Selected snapshot</th>
                <th className="right">Δ</th>
                <th aria-label="Magnitude" />
              </tr>
            </thead>
            <tbody>
              {(() => {
                const maxAbsPct = data.reduce((m, item) => {
                  const p = typeof item.pct_delta === "number" && Number.isFinite(item.pct_delta) ? Math.abs(item.pct_delta) : 0;
                  return Math.max(m, p);
                }, 0);
                return data.map((change) => {
                  const pct = typeof change.pct_delta === "number" && Number.isFinite(change.pct_delta) ? change.pct_delta : null;
                  const numDelta =
                    typeof change.numeric_delta === "number" && Number.isFinite(change.numeric_delta)
                      ? change.numeric_delta
                      : typeof change.old_value === "number" && typeof change.new_value === "number"
                        ? change.new_value - change.old_value
                        : null;
                  return (
                    <tr key={change.key_path} data-key={change.key_path}>
                      <th title={change.key_path}>{humanizeKeyPath(change.key_path)}</th>
                      <td className="right"><ParameterValue value={change.old_value} /></td>
                      <td className="right"><ParameterValue value={change.new_value} /></td>
                      <td className="right mono">
                        {numDelta !== null ? formatSigned(numDelta) : "—"}
                        {pct !== null ? ` (${formatPct(pct)})` : ""}
                      </td>
                      <td>
                        {pct !== null && maxAbsPct > 0 && <DeltaBar value={pct} maxAbs={maxAbsPct} />}
                      </td>
                    </tr>
                  );
                });
              })()}
            </tbody>
          </table>
        </div>
      ) : <p role={error ? "alert" : "status"}>{error ?? (loading ? "Comparing YAML…" : "No parameter changes.")}</p>}
    </div>
  );
}

export function ParquetViewer({ resource }: Props) {
  const load = useCallback(async () => {
    const blob = resource.file.data;
    const { compressors } = await import("hyparquet-compressors");
    return parquetReadObjects({
      file: { byteLength: blob.size, slice: (start, end) => blob.slice(start, end).arrayBuffer() },
      rowEnd: 200,
      compressors,
    });
  }, [resource.file]);
  const { data, error, loading } = useResource(load);
  const [selected, setSelected] = useState("");
  const columns = Object.keys(data?.[0] ?? {});
  const numeric = columns.filter((column) => data?.some((row) => typeof row[column] === "number" && Number.isFinite(row[column])));
  const column = numeric.includes(selected) ? selected : numeric[0];
  const samples = column ? (data ?? []).map((row, i) => ({ value: row[column], i }))
    .filter((sample): sample is { value: number; i: number } => typeof sample.value === "number" && Number.isFinite(sample.value)) : [];
  const values = samples.map(({ value }) => value);
  const min = Math.min(...values);
  const span = Math.max(...values) - min || 1;
  return (
    <div className="file-content">
      {error && <p role="alert">{error}</p>}
      {loading && <p role="status">Reading Parquet…</p>}
      {column && <div>
        <select className="ref-select" aria-label="Chart column" value={column} onChange={(event) => setSelected(event.target.value)}>
          {numeric.map((name) => <option key={name} value={name}>{humanizeIdentifier(name)}</option>)}
        </select>
        <svg className="parquet-chart" viewBox="0 0 660 140" role="img" aria-label={`${column} across sampled rows`}>
          <polyline fill="none" stroke="var(--accent)" strokeWidth="2"
            points={samples.map(({ i, value }) => `${10 + i / Math.max((data?.length ?? 1) - 1, 1) * 640},${130 - (value - min) / span * 120}`).join(" ")} />
        </svg>
      </div>}
      {data !== null && <><p>{data.length ? `Showing ${data.length} rows (up to 200)` : "No rows."}</p>
        {data.length > 0 && <div className="parquet-table-wrap"><table className="data-table data-table--fit mono"><thead><tr>{columns.map((name) => <th key={name} title={name}>{humanizeIdentifier(name, { compact: true })}</th>)}</tr></thead>
          <tbody>{data.map((row, index) => <tr key={index}>{columns.map((name) => {
            const cell = row[name];
            if (cell !== null && typeof cell === "object") {
              return <td key={name}><ParameterValue value={cell} /></td>;
            }
            return <td key={name} title={cell == null ? undefined : String(cell)}>{formatScalar(cell)}</td>;
          })}</tr>)}</tbody>
        </table></div>}</>}
    </div>
  );
}
