import React, { useCallback, useState, type FormEvent } from "react";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { Dialog } from "../../components/ui/Dialog";
import { humanizeCircuit } from "../../core/formatLabel";
import { useResource } from "../../core/useResource";

interface LapPreviewItem {
  circuit: string;
  category: string;
  track_length_m: number;
  lap_time_s: number;
  sector_times_s: number[];
  top_speed_kmh: number;
  avg_speed_kmh: number;
  max_lat_g: number;
  max_brake_g: number;
  points: [number, number][];
}

export const TrackVehiclePreview: React.FC<{ rev: string; path: string }> = ({ rev, path }) => {
  const { client, staticDemo } = useSession();
  const { repo, defaultBranch, branches, canWrite, refresh } = useRepo();

  const isTrackFile = /^tracks\/.+\.(json|yaml|yml|csv|gpx)$/i.test(path);
  const [importOpen, setImportOpen] = useState(false);
  const [importName, setImportName] = useState("custom_track");
  const [importFilename, setImportFilename] = useState("track.csv");
  const [importContent, setImportContent] = useState("");
  const [closedLoop, setClosedLoop] = useState(true);
  const [importBusy, setImportBusy] = useState(false);
  const [importError, setImportError] = useState("");
  const [importNotice, setImportNotice] = useState("");

  const loadPreview = useCallback(async () => {
    if (!client.mutate) return null;
    const body = isTrackFile
      ? { rev, custom_track_path: path }
      : { rev, vehicle_path: path };
    return client.mutate<{ results: LapPreviewItem[] }>(repo, "lapsim/preview", body);
  }, [client, repo, rev, path, isTrackFile]);

  const res = useResource(!staticDemo && client.mutate ? loadPreview : null, `lapsim:${repo}:${rev}:${path}`);
  const results = res.data?.results ?? [];

  const targetBranch = branches.find((b) => b.name === rev)?.name || defaultBranch || "main";
  const parentSnap = branches.find((b) => b.name === targetBranch)?.target ?? null;

  async function handleImport(event: FormEvent) {
    event.preventDefault();
    if (!client.mutate || importBusy || !importContent.trim()) return;
    setImportBusy(true);
    setImportError("");
    setImportNotice("");
    try {
      const resp = await client.mutate<{
        preview: { track_length_m: number; baseline_lap_time_s: number };
        committed?: { path: string; snapshot_id: string };
      }>(repo, "tracks/import", {
        filename: importFilename,
        content: importContent,
        name: importName.trim() || undefined,
        closed_loop: closedLoop,
        commit_branch: targetBranch,
        parent: parentSnap,
      });
      setImportNotice(
        `Imported ${resp.committed?.path ?? importName} (${resp.preview.track_length_m.toFixed(0)} m, baseline ${resp.preview.baseline_lap_time_s.toFixed(2)} s).`,
      );
      setImportOpen(false);
      setImportContent("");
      refresh();
    } catch (err) {
      setImportError(err instanceof Error ? err.message : String(err));
    } finally {
      setImportBusy(false);
    }
  }

  if (staticDemo || (!results.length && !res.loading)) return null;

  const mapTrack = results[0];
  let mapSvgPath = "";
  if (mapTrack && mapTrack.points.length >= 2) {
    const xs = mapTrack.points.map((p) => p[0]);
    const ys = mapTrack.points.map((p) => p[1]);
    const minX = Math.min(...xs);
    const maxX = Math.max(...xs);
    const minY = Math.min(...ys);
    const maxY = Math.max(...ys);
    const span = Math.max(maxX - minX, maxY - minY, 1);
    const scale = 180 / span;
    mapSvgPath = mapTrack.points
      .map(
        (p, i) =>
          `${i === 0 ? "M" : "L"}${(20 + (p[0] - minX) * scale).toFixed(1)},${(200 - (p[1] - minY) * scale).toFixed(1)}`,
      )
      .join(" ");
  }

  return (
    <section className="section-panel pr-card-pad">
      <div className="section-panel-head">
        <span className="section-panel-title">
          Instant Rust Lap-Sim Preview ({isTrackFile ? "Custom Track" : "Vehicle Setup"})
        </span>
        {canWrite && (
          <button type="button" className="btn btn-sm" onClick={() => setImportOpen(true)}>
            Import CSV / GPX track
          </button>
        )}
      </div>
      {importNotice && <p className="form-notice" role="status">{importNotice}</p>}
      {res.loading && results.length === 0 ? (
        <p className="muted">Simulating lap profile in Rust…</p>
      ) : (
        <div className="lapsim-preview-grid">
          <div className="table-scroll">
            <table className="data-table mono">
              <thead>
                <tr>
                  <th>Circuit</th>
                  <th className="right col-fit">Length</th>
                  <th className="right col-fit">Lap time</th>
                  <th className="right col-fit">Top speed</th>
                  <th className="right col-fit">Max lat g</th>
                </tr>
              </thead>
              <tbody>
                {results.map((r) => (
                  <tr key={r.circuit}>
                    <td title={r.circuit}>{humanizeCircuit(r.circuit)}</td>
                    <td className="right col-fit">{r.track_length_m.toFixed(0)} m</td>
                    <td className="right col-fit"><strong>{r.lap_time_s.toFixed(3)} s</strong></td>
                    <td className="right col-fit">{r.top_speed_kmh.toFixed(1)} km/h</td>
                    <td className="right col-fit">{r.max_lat_g.toFixed(2)} g</td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          {mapSvgPath && (
            <svg viewBox="0 0 220 220" className="lapsim-mini-map" role="img" aria-label="Track outline">
              <path d={mapSvgPath} fill="none" stroke="var(--accent)" strokeWidth={2.5} strokeLinejoin="round" />
            </svg>
          )}
        </div>
      )}

      <Dialog
        open={importOpen}
        title="Import custom GPS / CSV / GPX track"
        description="Paste or upload GPS (lat,lon), XY (x_m,y_m), OptimumLap/MoTeC (distance_m,radius_m), or GPX XML to validate and save into tracks/."
        onClose={() => setImportOpen(false)}
      >
        <form className="account-form" onSubmit={(e) => void handleImport(e)}>
          <div className="upload-stl-options">
            <label className="form-field">
              <span>Track name</span>
              <input value={importName} disabled={importBusy} onChange={(e) => setImportName(e.target.value)} required />
            </label>
            <label className="form-field">
              <span>Format</span>
              <select
                className="ref-select form-select"
                value={importFilename}
                disabled={importBusy}
                onChange={(e) => setImportFilename(e.target.value)}
              >
                <option value="track.csv">CSV (GPS / XY / Curvature)</option>
                <option value="track.gpx">GPX XML</option>
                <option value="track.json">TrackSpec JSON</option>
              </select>
            </label>
          </div>
          <label className="form-checkbox">
            <input
              type="checkbox"
              checked={closedLoop}
              disabled={importBusy}
              onChange={(e) => setClosedLoop(e.target.checked)}
            />
            <span>Closed circuit loop (uncheck for point-to-point autocross/accel)</span>
          </label>
          <label className="form-field">
            <span>Track file content</span>
            <textarea
              rows={6}
              value={importContent}
              placeholder={"x_m,y_m\n0,0\n60,0\n80,25\n60,50\n0,50\n-20,25"}
              disabled={importBusy}
              onChange={(e) => setImportContent(e.target.value)}
              required
            />
          </label>
          {importError && <p className="form-error" role="alert">{importError}</p>}
          <div className="modal-actions">
            <button type="button" className="btn" disabled={importBusy} onClick={() => setImportOpen(false)}>
              Cancel
            </button>
            <button type="submit" className="btn btn-primary" disabled={importBusy || !importContent.trim()}>
              {importBusy ? "Importing…" : `Import & commit to ${targetBranch}`}
            </button>
          </div>
        </form>
      </Dialog>
    </section>
  );
};
