import { useEffect, useRef, useState } from "react";
import { useConfirm } from "../../components/ui/Dialog";
import type { ApiClient } from "../../core/api";
import type { ThemeSpec } from "../../themes";
import { MeshMergeViewport } from "./MeshMergeViewport";
import { MeshRegionList } from "./MeshRegionList";
import {
  validationBadgeClass,
  type MeshGroupSummary,
  type MeshMergePreviewPayload,
  type MeshMergeRegion,
  type MeshPreviewSide,
  type MeshRegionsPage,
  type PendingMergeState,
} from "./meshMergeTypes";

interface MeshMergeReviewProps {
  client: ApiClient;
  repo: string;
  branch: string;
  theme: ThemeSpec;
  pending: PendingMergeState;
  ordinaryConflictCount: number;
  onUpdated: () => void;
}

export function MeshMergeReview({
  client,
  repo,
  branch,
  theme,
  pending,
  ordinaryConflictCount,
  onUpdated,
}: MeshMergeReviewProps) {
  const confirm = useConfirm();
  const uploadInputRef = useRef<HTMLInputElement | null>(null);
  const meshMerge = pending.mesh_merge;
  const groups = meshMerge?.groups ?? [];
  const [selectedGroupPath, setSelectedGroupPath] = useState(groups[0]?.path ?? "");
  const activeGroup: MeshGroupSummary | undefined =
    groups.find((g) => g.path === selectedGroupPath) ?? groups[0];

  const [regionsPage, setRegionsPage] = useState<MeshRegionsPage | null>(null);
  const [selectedRegionId, setSelectedRegionId] = useState<string | null>(null);
  const [previewSide, setPreviewSide] = useState<MeshPreviewSide>("ours");
  const [previewPayload, setPreviewPayload] = useState<MeshMergePreviewPayload | null>(null);
  const [previewLoading, setPreviewLoading] = useState(false);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");
  const [notice, setNotice] = useState("");

  const generation = meshMerge?.generation ?? pending.generation ?? 0;
  const opId = meshMerge?.operation_id ?? pending.operation_id ?? "";
  const canApprove = Boolean(pending.permissions?.can_approve);
  const canWrite = Boolean(pending.permissions?.can_write);
  const canAbort = Boolean(pending.permissions?.can_abort);

  const [cursor, setCursor] = useState(0);
  const [regionsError, setRegionsError] = useState("");
  const groupPath = activeGroup?.path;
  const candidateId = activeGroup?.candidate_id ?? null;
  const mergeQuery = new URLSearchParams({
    branch, operation_id: opId, expected_generation: String(generation),
  });

  useEffect(() => {
    setCursor(0);
    setSelectedRegionId(null);
  }, [groupPath, opId, generation]);

  useEffect(() => {
    let current = true;
    setRegionsPage(null);
    setRegionsError("");
    setSelectedRegionId(null);
    if (!client.repoData || !groupPath) return;
    void client.repoData<MeshRegionsPage>(repo, "merge/regions", {
      branch, group: groupPath, cursor: String(cursor), limit: "100", operation_id: opId,
    }).then((page) => {
      if (!current) return;
      if (page.generation !== generation || page.operation_id !== opId || page.group_key !== groupPath) {
        throw new Error("Review changed. Refresh before choosing a region.");
      }
      setRegionsPage(page);
    }).catch((err) => {
      if (current) setRegionsError(err instanceof Error ? err.message : String(err));
    });
    return () => { current = false; };
  }, [client, repo, branch, groupPath, generation, opId, cursor]);

  useEffect(() => {
    let current = true;
    setPreviewPayload(null);
    setPreviewError(null);
    if (!client.repoData || !groupPath) return;
    if (previewSide === "result" && !candidateId) {
      setPreviewSide("ours");
      return;
    }
    setPreviewLoading(true);
    void client.repoData<MeshMergePreviewPayload>(repo, "merge/preview", {
      branch, group: groupPath, side: previewSide, max_triangles: "20000", operation_id: opId,
      expected_generation: String(generation),
    }).then((data) => {
      if (!current) return;
      if (data.group_key !== groupPath || data.side !== previewSide || (data.candidate_id ?? null) !== candidateId) {
        throw new Error("Preview no longer matches the review. Refresh to inspect the current mesh.");
      }
      setPreviewPayload(data);
    }).catch((err) => {
      if (current) setPreviewError(err instanceof Error ? err.message : String(err));
    }).finally(() => {
      if (current) setPreviewLoading(false);
    });
    return () => { current = false; };
  }, [client, repo, branch, groupPath, previewSide, generation, opId, candidateId]);

  async function runAction(label: string, fn: () => Promise<void>) {
    setBusy(true);
    setError("");
    setNotice("");
    try {
      await fn();
      setNotice((message) => message || label);
      onUpdated();
    } catch (err) {
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setBusy(false);
    }
  }

  const prepared = pending.status === "prepared";
  const published = pending.status === "published";
  const readyToFinish = (prepared || published || meshMerge?.phase === "ready") && ordinaryConflictCount === 0;
  const completionActions = (
    <>
      <button
        type="button"
        className="btn btn-primary"
        disabled={busy || !canApprove || !readyToFinish}
        onClick={() =>
          void runAction("Published merged snapshot.", async () => {
            try {
              await client.mutate!(repo, `merge?${mergeQuery}`, undefined, "PUT");
            } catch (err) {
              onUpdated();
              throw err;
            }
          })
        }
      >
        {published ? "Finish recording merge" : prepared ? "Retry publication" : "Finish merge"}
      </button>
      {!published && <button
        type="button"
        className="btn btn-danger"
        disabled={busy || !canAbort}
        onClick={async () => {
          const ok = await confirm({
            title: "Abort pending mesh merge",
            message: `Cancel the pending mesh merge on "${branch}"?`,
            confirmLabel: "Abort merge",
            danger: true,
          });
          if (!ok) return;
          await runAction("Aborted pending merge.", async () => {
            await client.mutate!(repo, `merge?${mergeQuery}`, undefined, "DELETE");
          });
        }}
      >
        Abort
      </button>}
    </>
  );

  if (prepared || published) {
    return (
      <section className="mesh-merge-panel" aria-label="OpenFOAM mesh merge publication">
        <p>{published
          ? "The branch has been updated. Finish recording the merge to close this review."
          : "The reviewed snapshot is ready. Retry publication when the blocker is cleared."}</p>
        {error && <p role="alert">{error}</p>}
        <div className="mesh-actions-bar">{completionActions}</div>
      </section>
    );
  }

  if (!meshMerge || !activeGroup) return null;
  const currentGroup = activeGroup;

  const selectedRegion: MeshMergeRegion | null =
    regionsPage?.regions.find((r) => r.region_id === selectedRegionId) ?? null;

  async function handleAcceptCandidate(group: MeshGroupSummary) {
    if (!group.candidate_id || !client.mutate) return;
    const mutate = client.mutate;
    await runAction(`Approved candidate ${group.candidate_id.slice(0, 12)}.`, async () => {
      await mutate(repo, "merge/accept", {
        branch,
        candidate_id: group.candidate_id,
        operation_id: opId,
        expected_generation: generation,
      });
    });
  }

  async function handleResolveRegion(regionId: string, choice: "ours" | "theirs" | "base") {
    if (!client.mutate) return;
    const mutate = client.mutate;
    await runAction(`Resolved region ${regionId.slice(0, 12)} using ${choice}.`, async () => {
      await mutate(repo, "resolve", {
        branch,
        path: currentGroup.path,
        region: regionId,
        side: choice,
        operation_id: opId,
        expected_generation: generation,
      });
    });
  }

  async function handleWholeSide(side: "ours" | "theirs" | "base") {
    if (!client.mutate) return;
    const mutate = client.mutate;
    const ok = await confirm({
      title: `Use entire ${side} mesh`,
      message: `Replace all merged changes in "${currentGroup.path}" with the entire "${side}" version? Unrelated edits from the other side will be discarded.`,
      confirmLabel: `Use entire ${side}`,
      danger: true,
    });
    if (!ok) return;
    await runAction(`Selected whole ${side} mesh for ${currentGroup.path}.`, async () => {
      await mutate(repo, "resolve", {
        branch,
        path: currentGroup.path,
        side,
        whole_mesh: true,
        operation_id: opId,
        expected_generation: generation,
      });
    });
  }

  async function handleRegenerate() {
    if (!client.mutate) return;
    const mutate = client.mutate;
    await runAction("Checked regeneration status.", async () => {
      const resp = await mutate<{ status?: string; guidance?: string }>(
        repo,
        "merge/regenerate",
        {
          branch,
          group: currentGroup.path,
          recipe: currentGroup.recipe_profile ?? undefined,
          operation_id: opId,
          expected_generation: generation,
        },
      );
      if (resp.status === "plugin_unavailable" && resp.guidance) {
        setNotice(resp.guidance);
      }
    });
  }

  async function handleUploadZip(file: File | null) {
    if (!file || !client.uploadForm) return;
    const upload = client.uploadForm;
    await runAction(`Validated and adopted replacement mesh for ${currentGroup.path}.`, async () => {
      const form = new FormData();
      form.append("branch", branch);
      form.append("operation_id", opId);
      form.append("group", currentGroup.path);
      form.append("expected_generation", String(generation));
      form.append("archive", file);
      await upload(repo, "merge/upload", form);
    });
  }

  const mandatory = activeGroup.validation?.mandatory;

  return (
    <section className="mesh-merge-panel" aria-label="OpenFOAM mesh merge review">
      <div className="mesh-merge-header">
        <div>
          <h3>OpenFOAM polyMesh Review</h3>
          <p className="muted mono">
            Operation {opId.slice(0, 12)} · Phase: {meshMerge.phase} · Generation {generation}
          </p>
        </div>
        {groups.length > 1 && (
          <select
            className="ref-select"
            aria-label="Select mesh group"
            value={activeGroup.path}
            onChange={(e) => setSelectedGroupPath(e.target.value)}
          >
            {groups.map((g) => (
              <option key={g.path} value={g.path}>
                {g.path} ({g.outcome})
              </option>
            ))}
          </select>
        )}
      </div>

      {error && <p className="form-error" role="alert">{error}</p>}
      {notice && <p className="form-notice" role="status">{notice}</p>}

      <div className="mesh-group-summary">
        <div className="mesh-group-head">
          <strong className="mono">{activeGroup.path}</strong>
          <span className="pill">{activeGroup.outcome.replaceAll("_", " ")}</span>
          <span className={`pill ${validationBadgeClass(mandatory)}`}>
            validation: {mandatory ?? "incomplete"}
          </span>
          {activeGroup.approved && <span className="pill mesh-badge-pass">approved</span>}
        </div>
        <div className="mesh-group-facts mono">
          <span>Origin: {activeGroup.origin}</span>
          <span>Identity: {activeGroup.identity}</span>
          {activeGroup.candidate_id && <span>Candidate: {activeGroup.candidate_id.slice(0, 12)}</span>}
          <span>
            Points — ours: {activeGroup.counts.ours_only.toLocaleString()},
            theirs: {activeGroup.counts.theirs_only.toLocaleString()},
            identical: {activeGroup.counts.identical.toLocaleString()},
            divergent: {activeGroup.counts.divergent.toLocaleString()}
          </span>
        </div>
        {activeGroup.reason_codes.length > 0 && (
          <p className="muted">Reasons: {activeGroup.reason_codes.join(", ")}</p>
        )}
        {activeGroup.stale_inputs && activeGroup.stale_inputs.length > 0 && (
          <p className="form-error">Stale generation inputs: {activeGroup.stale_inputs.join(", ")}</p>
        )}
      </div>

      <MeshMergeViewport
        key={activeGroup.path}
        payload={previewPayload}
        side={previewSide}
        loading={previewLoading}
        error={previewError}
        selectedRegion={selectedRegion}
        theme={theme}
        onSelectSide={setPreviewSide}
        hasResultCandidate={Boolean(activeGroup.candidate_id)}
      />

      {regionsError && <p role="alert">{regionsError}</p>}
      {regionsPage && <MeshRegionList
        regions={regionsPage?.regions ?? []}
        total={regionsPage?.total ?? activeGroup.region_count}
        selectedId={selectedRegionId}
        canWrite={canWrite && canApprove}
        busy={busy}
        onSelect={(reg) => setSelectedRegionId(reg.region_id)}
        onResolve={(regionId, choice) => void handleResolveRegion(regionId, choice)}
      />}
      {regionsPage && regionsPage.total > 100 && (
        <nav aria-label="Mesh regions">
          <button type="button" disabled={!cursor} onClick={() => setCursor(Math.max(0, cursor - 100))}>
            Previous regions
          </button>
          <span>{cursor + 1}–{cursor + regionsPage.regions.length} of {regionsPage.total}</span>
          <button type="button" disabled={regionsPage.next_cursor === null}
            onClick={() => setCursor(regionsPage.next_cursor ?? cursor)}>
            Next regions
          </button>
        </nav>
      )}

      <div className="mesh-actions-bar">
        {activeGroup.candidate_id && !activeGroup.approved && (
          <button
            type="button"
            className="btn btn-primary"
            disabled={busy || !canApprove || mandatory !== "pass" || activeGroup.outcome !== "possible_auto_merge"}
            onClick={() => void handleAcceptCandidate(activeGroup)}
          >
            Accept proposed merge
          </button>
        )}
        <button
          type="button"
          className="btn"
          disabled={busy || !canApprove}
          onClick={() => void handleWholeSide("ours")}
        >
          Use entire ours
        </button>
        <button
          type="button"
          className="btn"
          disabled={busy || !canApprove}
          onClick={() => void handleWholeSide("theirs")}
        >
          Use entire theirs
        </button>
        <button
          type="button"
          className="btn"
          disabled={busy || !canApprove}
          onClick={() => void handleRegenerate()}
        >
          Regenerate mesh
        </button>
        {client.uploadForm && (
          <>
            <input
              ref={uploadInputRef}
              type="file"
              accept=".zip"
              className="mesh-hidden-input"
              onChange={(e) => {
                const f = e.target.files?.[0] ?? null;
                e.target.value = "";
                void handleUploadZip(f);
              }}
            />
            <button
              type="button"
              className="btn"
              disabled={busy || !canApprove}
              onClick={() => uploadInputRef.current?.click()}
            >
              Supply regenerated mesh
            </button>
          </>
        )}
        {completionActions}
      </div>
    </section>
  );
}
