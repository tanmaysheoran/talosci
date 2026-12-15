import React, { useCallback, useState } from "react";
import { useRepo } from "../../app/RepoContext";
import { useSession } from "../../app/SessionContext";
import { Icon } from "../../components/ui/Icon";
import { useResource } from "../../core/useResource";
import { CfdStudyDialog } from "./CfdStudyDialog";

interface CaseSummary {
  rev: string;
  path: string;
  solver: string | null;
  end_time: number | string | null;
  delta_t: string | null;
  function_objects: string[];
  patches: string[];
  dicts: Record<string, boolean>;
  has_allrun: boolean;
  steps: string[];
}

export const CaseSummaryCard: React.FC<{
  rev: string;
  path: string;
}> = ({ rev, path }) => {
  const { client, session, staticDemo } = useSession();
  const { repo, canWrite, version } = useRepo();
  const [studyOpen, setStudyOpen] = useState(false);

  const load = useCallback(async () => {
    if (!client.repoData) return null;
    return client.repoData<CaseSummary>(repo, "models/case-summary", { rev, path });
  }, [client, repo, rev, path, version]);

  const res = useResource(load, `case:${repo}:${rev}:${path}`);
  const summary = res.data;
  const dockerCap = session?.capabilities?.docker;
  const dockerReady = Boolean(dockerCap?.enabled && dockerCap?.available);

  if (!summary) return null;

  const presentDicts = Object.entries(summary.dicts)
    .filter(([, ok]) => ok)
    .map(([name]) => name);

  return (
    <section className="section-panel case-summary-card">
      <div className="section-panel-head">
        <div className="inline-actions">
          <Icon name="terminal" size={15} />
          <span className="section-panel-title">OpenFOAM case</span>
          {summary.solver && <span className="pill pill-accent mono">{summary.solver}</span>}
          {summary.end_time !== null && summary.end_time !== undefined && (
            <span className="pill mono">endTime {summary.end_time}</span>
          )}
          {summary.has_allrun && <span className="pill">Allrun</span>}
        </div>
        {canWrite && !staticDemo && (
          <div className="inline-actions">
            {!dockerReady && (
              <span className="muted cfd-disabled-reason">
                {dockerCap?.reason || "Docker CFD workers disabled"}
              </span>
            )}
            <button
              type="button"
              className="btn btn-sm btn-primary"
              disabled={!dockerReady}
              title={!dockerReady ? dockerCap?.reason : undefined}
              onClick={() => setStudyOpen(true)}
            >
              <Icon name="play" size={14} />
              <span>Run this case</span>
            </button>
          </div>
        )}
      </div>

      <div className="case-summary-grid">
        <div>
          <div className="case-summary-label">Detected dicts</div>
          <div className="case-summary-pills mono">
            {presentDicts.length > 0
              ? presentDicts.map((d) => <span key={d} className="pill">{d}</span>)
              : <span className="muted">controlDict only</span>}
          </div>
        </div>
        <div>
          <div className="case-summary-label">Patches (0/U)</div>
          <div className="case-summary-pills mono">
            {summary.patches.length > 0
              ? summary.patches.map((p) => <span key={p} className="pill">{p}</span>)
              : <span className="muted">—</span>}
          </div>
        </div>
        <div>
          <div className="case-summary-label">Function objects</div>
          <div className="case-summary-pills mono">
            {summary.function_objects.length > 0
              ? summary.function_objects.map((fn) => <span key={fn} className="pill">{fn}</span>)
              : <span className="muted">None</span>}
          </div>
        </div>
        <div>
          <div className="case-summary-label">Execution steps</div>
          <div className="case-summary-pills mono">
            {summary.steps.map((step, i) => (
              <span key={`${step}-${i}`} className="pill">{step}</span>
            ))}
          </div>
        </div>
      </div>

      <CfdStudyDialog
        open={studyOpen}
        kind="openfoam_case"
        rev={summary.rev || rev}
        path={path}
        onClose={() => setStudyOpen(false)}
      />
    </section>
  );
};
