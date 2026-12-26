import { useState } from "react";
import { Viewport3D } from "../../components/cad/Viewport3D";
import type { ApiClient } from "../../core/api";
import { useMeshPair } from "../../core/useMeshPair";
import type { ThemeSpec } from "../../themes";
import { MeshMergeReview } from "../../viewers/review/MeshMergeReview";
import type { PendingMergeState as PendingMerge } from "../../viewers/review/meshMergeTypes";

export function isPendingMerge(merge: PendingMerge | null | undefined): boolean {
  return merge?.status === "conflict" || Boolean(merge?.pending);
}

export interface PendingMergePanelProps {
  client: ApiClient;
  repo: string;
  theme: ThemeSpec;
  branch: string;
  pending: PendingMerge | null;
  refreshMetadata: () => void;
  onNotice: (message: string) => void;
}

function ConflictPreview({
  client,
  repo,
  theme,
  merge,
  path,
}: Pick<PendingMergePanelProps, "client" | "repo" | "theme"> & { merge: PendingMerge; path: string }) {
  const { baseMesh, headMesh, loading, viewKey, control, error, reload } =
    useMeshPair(client, repo, merge.parent!, merge.source!, path);
  const [expanded, setExpanded] = useState(false);
  return <div className="file-viewport">
    <Viewport3D key={path} baseMesh={baseMesh} headMesh={headMesh}
      meshDiff={null} geometryCheck={null} meshPath={path} baseLabel="Ours" headLabel="Theirs"
      viewKey={viewKey} preview={control} loadError={error} onRetryLoad={reload}
      loading={loading} expanded={expanded} onToggleExpand={() => setExpanded(!expanded)} theme={theme} initialMode="split" />
  </div>;
}

export function PendingMergePanel(host: PendingMergePanelProps) {
  const { client, repo, branch, refreshMetadata, onNotice } = host;
  const [resolution, setResolution] = useState<{ path: string; text: string } | null>(null);
  const [preview, setPreview] = useState("");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);
  const pending = { data: host.pending };
  const query = `merge?branch=${encodeURIComponent(branch)}`;
  const reviewVersion = pending.data?.operation_id
    ? { operation_id: pending.data.operation_id, expected_generation: pending.data.generation }
    : {};
  const ordinaryConflicts = (pending.data?.conflicts ?? []).filter(
    (c) => !(pending.data?.mesh_merge && c.kind === "binary:mesh.openfoam"),
  );

  async function mutate(endpoint: string, method: string, body?: unknown): Promise<unknown> {
    setError("");
    setBusy(true);
    try {
      const result = await client.mutate!(repo, endpoint, body, method);
      refreshMetadata();
      return result;
    } catch (error) {
      setError(error instanceof Error ? error.message : String(error));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="account-form">
      {error && <p className="form-error" role="alert">{error}</p>}
      {pending.data?.operation_id && (
        <MeshMergeReview
          client={client}
          repo={repo}
          branch={branch}
          theme={host.theme}
          pending={pending.data}
          ordinaryConflictCount={ordinaryConflicts.length}
          onUpdated={refreshMetadata}
        />
      )}
      {ordinaryConflicts.length > 0 && <h3>Resolve merge conflicts</h3>}
      {ordinaryConflicts.map(({ path, kind, text }) => <div className="account-row" key={path}>
        <span>{path} · {kind}</span>
        {path.toLowerCase().endsWith(".stl") && <button type="button" className="btn" onClick={() => setPreview(preview === path ? "" : path)}>Compare meshes</button>}
        {!/^binary/.test(kind) && <button type="button" className="btn" disabled={busy}
          onClick={async () => {
            try {
              if (typeof text === "string") {
                setResolution({ path, text });
              } else {
                const file = await client.file(repo, pending.data!.parent!, path);
                setResolution({ path, text: await file.data.text() });
              }
            } catch (err) { setError(String(err)); }
          }}>Edit resolution</button>}
        {resolution?.path === path && <label>Resolved contents
          <textarea rows={10} value={resolution.text} onChange={e => setResolution({ path, text: e.target.value })} />
          <button type="button" className="btn" disabled={busy} onClick={async () => {
            if (await mutate("resolve", "POST", { branch, path, side: "manual", text: resolution.text, ...reviewVersion })) {
              setResolution(null);
            }
          }}>Save resolution</button>
        </label>}
        {(["ours", "theirs"] as const).map((side) => <button type="button" className="btn" key={side} disabled={busy}
          onClick={() => void mutate("resolve", "POST", { branch, path, side, ...reviewVersion })}>Choose {side}</button>)}
      </div>)}
      {pending.data && ordinaryConflicts.some(({ path }) => path === preview) &&
        <ConflictPreview {...host} merge={pending.data} path={preview} />}
      {!pending.data?.operation_id && <div className="account-row">
        <button type="button" className="btn btn-primary" disabled={busy || Boolean(ordinaryConflicts.length)} onClick={async () => {
          if (await mutate(query, "PUT")) onNotice("Merged successfully.");
        }}>Finish merge</button>
        <button type="button" className="btn" disabled={busy} onClick={() => void mutate(query, "DELETE")}>Cancel merge</button>
      </div>}
    </div>
  );
}
