import React, { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Link, useNavigate, useParams } from "react-router";
import { actionsPath, blobPath, comparePath, runPath } from "../app/paths";
import { useRepo } from "../app/RepoContext";
import { useSession } from "../app/SessionContext";
import { useTheme } from "../app/ThemeContext";
import { ConvergenceCharts, extractTelemetrySeries } from "../components/charts/ConvergenceCharts";
import { DagGraph } from "../components/charts/DagGraph";
import { GateStatus } from "../components/diff/GateStatus";
import { Icon } from "../components/ui/Icon";
import { ErrorState, LoadingState } from "../components/ui/StatusMessage";
import { Viewport3D } from "../components/cad/Viewport3D";
import { appRoot, eventSeq, type RunEvent } from "../core/api";
import {
  humanizeIdentifier,
  humanizeSentence,
  humanizeStage,
} from "../core/formatLabel";
import { useResource } from "../core/useResource";
import type { ForceSample, ResidualSample, SurfaceFieldBundle } from "../types";

interface StageReportItem {
  stage: string;
  worker: string;
  cache_hit: boolean;
  wall_seconds: number;
  atr_units: number;
  metrics: Record<string, unknown>;
  outputs: Record<string, string>;
}

export const RunPage: React.FC = () => {
  const { client } = useSession();
  const { repo, canWrite, defaultBranch, refresh } = useRepo();
  const { theme } = useTheme();
  const { runId = "" } = useParams();
  const navigate = useNavigate();

  const loadRun = useCallback(async () => {
    if (!client.getRun) throw new Error("Run details are unavailable.");
    return client.getRun(repo, runId);
  }, [client, repo, runId]);

  const runRes = useResource(runId ? loadRun : null, `run:${repo}:${runId}`);
  const run = runRes.data;

  const dagRev = run?.rev || "HEAD";
  const loadDag = useCallback(() => client.dag(repo, dagRev), [client, repo, dagRev]);
  const dagRes = useResource(run ? loadDag : null);

  const [events, setEvents] = useState<RunEvent[]>([]);
  const [stageStates, setStageStates] = useState<Record<string, string>>({});
  const [streamError, setStreamError] = useState("");
  const [cancelling, setCancelling] = useState(false);
  const [rerunning, setRerunning] = useState(false);
  const [showFullLog, setShowFullLog] = useState(false);
  const [fullLog, setFullLog] = useState<string | null>(null);
  const [outputResiduals, setOutputResiduals] = useState<{
    history: ResidualSample[];
    forces_history: ForceSample[];
  } | null>(null);
  const [surfaceField, setSurfaceField] = useState<SurfaceFieldBundle | null>(null);
  const [fieldExpanded, setFieldExpanded] = useState(false);
  const lastSeqRef = useRef(-1);
  const logEndRef = useRef<HTMLDivElement>(null);

  const isActive = run?.state === "queued" || run?.state === "running";

  useEffect(() => {
    setEvents([]);
    setStageStates({});
    setFullLog(null);
    setShowFullLog(false);
    setOutputResiduals(null);
    setSurfaceField(null);
    lastSeqRef.current = -1;
  }, [runId]);

  useEffect(() => {
    if (!run || !client.streamRun) return;
    if (!isActive && events.length > 0) return;

    const controller = new AbortController();
    setStreamError("");

    client.streamRun(
      repo,
      run.id,
      (event) => {
        const seq = eventSeq(event);
        if (seq !== null && seq > lastSeqRef.current) lastSeqRef.current = seq;
        setEvents((prev) => [...prev.slice(-799), event]);
        const stage = event.meta?.stage;
        if (
          typeof stage === "string"
          && ["stage_started", "computed", "cache_hit"].includes(event.type ?? "")
        ) {
          setStageStates((prev) => ({ ...prev, [stage]: event.type! }));
        }
        if (event.type === "done" || event.type === "error") {
          runRes.reload();
          refresh();
        }
      },
      controller.signal,
      { after: lastSeqRef.current },
    ).catch((err: unknown) => {
      if (!controller.signal.aborted) {
        setStreamError(err instanceof Error ? err.message : String(err));
        runRes.reload();
      }
    });

    return () => controller.abort();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [run?.id, isActive]);

  useEffect(() => {
    logEndRef.current?.scrollIntoView({ block: "nearest" });
  }, [events.length]);

  useEffect(() => {
    if (!showFullLog || !run || !client.getRunLog) return;
    let mounted = true;
    void client.getRunLog(repo, run.id).then((text) => {
      if (mounted) setFullLog(text);
    });
    return () => { mounted = false; };
  }, [showFullLog, run, client, repo]);

  async function handleCancel() {
    if (!run || !client.cancelRun || cancelling) return;
    setCancelling(true);
    try {
      await client.cancelRun(repo, run.id);
      runRes.reload();
    } catch (err) {
      setStreamError(err instanceof Error ? err.message : String(err));
    } finally {
      setCancelling(false);
    }
  }

  async function handleRerun() {
    if (!run || !client.startRun || rerunning) return;
    setRerunning(true);
    try {
      const next = await client.startRun(repo, run.profile, {
        rev: run.branch || run.rev || undefined,
      });
      refresh();
      void navigate(runPath(repo, next.id));
    } catch (err) {
      setStreamError(err instanceof Error ? err.message : String(err));
    } finally {
      setRerunning(false);
    }
  }

  const reportObj = (run?.report ?? null) as {
    snapshot_id?: string | null;
    stages?: StageReportItem[];
    gates?: Array<{ name: string; status: string; detail: string }>;
  } | null;

  const configStages = useMemo(() => {
    const cfg = (run?.config ?? null) as {
      stages?: Record<string, { outputs?: Record<string, string> }>;
    } | null;
    return cfg?.stages ?? {};
  }, [run?.config]);

  const liveTelemetry = useMemo(() => extractTelemetrySeries(events), [events]);
  const visibleLogEvents = useMemo(
    () => events.filter((ev) => ev.type !== "telemetry"),
    [events],
  );

  // Hydrate completed run residuals & surface_field outputs for charts and 3D Cp/slice inspection
  useEffect(() => {
    if (!run || !reportObj?.stages?.length) return;
    let cancelled = false;

    const resStage = reportObj.stages.find((s) => s.outputs && "residuals" in s.outputs);
    if (resStage) {
      const url = new URL(
        `api/repos/${encodeURIComponent(repo)}/runs/${encodeURIComponent(run.id)}/outputs/${encodeURIComponent(resStage.stage)}/residuals`,
        appRoot(),
      ).toString();
      void fetch(url)
        .then((r) => (r.ok ? r.json() : null))
        .then((data) => {
          if (!cancelled && data && typeof data === "object") {
            setOutputResiduals({
              history: Array.isArray(data.history) ? (data.history as ResidualSample[]) : [],
              forces_history: Array.isArray(data.forces_history)
                ? (data.forces_history as ForceSample[])
                : [],
            });
          }
        })
        .catch(() => {});
    }

    const sfStage = reportObj.stages.find((s) => s.outputs && "surface_field" in s.outputs);
    if (sfStage) {
      const url = new URL(
        `api/repos/${encodeURIComponent(repo)}/runs/${encodeURIComponent(run.id)}/outputs/${encodeURIComponent(sfStage.stage)}/surface_field`,
        appRoot(),
      ).toString();
      void fetch(url)
        .then((r) => (r.ok ? r.json() : null))
        .then((data) => {
          if (
            !cancelled &&
            data &&
            typeof data === "object" &&
            (data.surface || (Array.isArray(data.slices) && data.slices.length > 0))
          ) {
            setSurfaceField(data as SurfaceFieldBundle);
          }
        })
        .catch(() => {});
    }

    return () => {
      cancelled = true;
    };
  }, [repo, run?.id, run?.state, reportObj?.stages]);

  const chartResiduals =
    (outputResiduals?.history?.length ?? 0) >= liveTelemetry.residuals.length
      ? (outputResiduals?.history ?? [])
      : liveTelemetry.residuals;
  const chartForces =
    (outputResiduals?.forces_history?.length ?? 0) >= liveTelemetry.forces.length
      ? (outputResiduals?.forces_history ?? [])
      : liveTelemetry.forces;

  if (runRes.loading && !run) {
    return (
      <div className="page-container gh-page">
        <LoadingState message="Loading run…" />
      </div>
    );
  }

  if (runRes.error || !run) {
    return (
      <div className="page-container gh-page">
        <ErrorState
          title="Run not found"
          message={runRes.error ?? "This run does not exist."}
          onRetry={runRes.reload}
        />
      </div>
    );
  }

  const outputStages = reportObj?.stages ?? [];
  const committedRev = reportObj?.snapshot_id || null;

  return (
    <div className="page-container gh-page">
      <div className="gh-page-head">
        <div>
          <div className="run-title-line">
            <Link to={actionsPath(repo)} className="crumb-link">Actions</Link>
            <span className="crumb-sep">/</span>
            <h1 className="gh-page-title">
              {run.title || `${run.profile} pipeline`}
            </h1>
            <span className={`pill run-state-pill state-${run.state}`}>{run.state}</span>
          </div>
          <p className="gh-page-subtitle mono">
            {run.id.slice(0, 12)} · {run.kind || "pipeline"} · actor {run.actor} · ref{" "}
            {run.branch || run.rev?.slice(0, 10) || "working"}
            {typeof run.atr_units === "number" ? ` · ${run.atr_units.toFixed(4)} AU` : ""}
          </p>
        </div>

        <div className="gh-page-actions">
          {committedRev && run.branch && (
            <Link
              to={comparePath(repo, defaultBranch || run.rev || committedRev, run.branch)}
              className="btn btn-sm"
            >
              <Icon name="diff" size={14} />
              <span>Compare {run.branch}</span>
            </Link>
          )}
          {canWrite && isActive && client.cancelRun && (
            <button type="button" className="btn btn-danger" disabled={cancelling} onClick={() => void handleCancel()}>
              {cancelling ? "Cancelling…" : "Cancel run"}
            </button>
          )}
          {canWrite && !isActive && client.startRun && run.kind !== "study" && (
            <button type="button" className="btn" disabled={rerunning} onClick={() => void handleRerun()}>
              <Icon name="play" size={14} />
              <span>{rerunning ? "Starting…" : "Re-run"}</span>
            </button>
          )}
        </div>
      </div>

      {(run.error || streamError) && (
        <div className="workspace-error" role="alert">
          {run.error || streamError}
        </div>
      )}

      {dagRes.data && (
        <section className="section-panel">
          <div className="section-panel-head">
            <span className="section-panel-title">Simulation DAG</span>
          </div>
          <DagGraph dag={dagRes.data} loading={dagRes.loading} stages={stageStates} />
        </section>
      )}

      {(chartResiduals.length > 0 || chartForces.length > 0) && (
        <ConvergenceCharts
          residuals={chartResiduals}
          forces={chartForces}
          live={isActive}
        />
      )}

      {surfaceField && (surfaceField.surface || surfaceField.slices.length > 0) && (
        <section className="section-panel">
          <div className="section-panel-head">
            <span className="section-panel-title">
              3D CFD Surface Field &amp; Wake Slices
            </span>
            <span className="muted mono">
              {surfaceField.surface ? `${surfaceField.surface.triangle_count.toLocaleString()} surface tris` : ""}
              {surfaceField.slices.length > 0 ? ` · ${surfaceField.slices.length} slice plane(s)` : ""}
            </span>
          </div>
          <div className="run-field-viewport">
            <Viewport3D
              baseMesh={null}
              headMesh={null}
              meshDiff={null}
              geometryCheck={null}
              meshPath={run.title || "CFD field"}
              baseLabel=""
              headLabel={run.branch || run.id.slice(0, 8)}
              loading={false}
              expanded={fieldExpanded}
              onToggleExpand={() => setFieldExpanded((v) => !v)}
              surfaceField={surfaceField}
              theme={theme}
            />
          </div>
        </section>
      )}

      {outputStages.length > 0 && (
        <section className="section-panel">
          <div className="section-panel-head">
            <span className="section-panel-title">Stage metrics &amp; outputs</span>
          </div>
          <div className="table-scroll">
            <table className="data-table mono">
              <thead>
                <tr>
                  <th className="col-fit">Stage</th>
                  <th className="col-fit">Status</th>
                  <th className="right col-fit">Wall</th>
                  <th>Key metrics</th>
                  <th>Outputs</th>
                </tr>
              </thead>
              <tbody>
                {outputStages.map((stage) => {
                  const metricPairs = Object.entries(stage.metrics || {})
                    .filter(([, v]) => typeof v === "number" || typeof v === "boolean" || typeof v === "string")
                    .slice(0, 6);
                  const stageOutputs = Object.entries(stage.outputs || {});
                  return (
                    <tr key={stage.stage}>
                      <td className="col-fit" title={stage.stage}>
                        <strong>{humanizeStage(stage.stage)}</strong>
                      </td>
                      <td className="col-fit">
                        <span className={`pill ${stage.cache_hit ? "" : "pill-accent"}`}>
                          {stage.cache_hit ? "Cache hit" : "Computed"}
                        </span>
                      </td>
                      <td className="right col-fit">{(stage.wall_seconds * 1000).toFixed(1)} ms</td>
                      <td>
                        <div className="pill-list">
                          {metricPairs.map(([k, v]) => (
                            <span key={k} className="pill" title={`${k}=${String(v)}`}>
                              {humanizeIdentifier(k, { compact: true })}{" "}
                              {typeof v === "number"
                                ? Number(v.toFixed(4))
                                : typeof v === "boolean"
                                  ? v
                                    ? "Yes"
                                    : "No"
                                  : String(v)}
                            </span>
                          ))}
                        </div>
                      </td>
                      <td>
                        <div className="inline-actions">
                          {stageOutputs.map(([name]) => {
                            const configuredPath = configStages[stage.stage]?.outputs?.[name];
                            const rawHref = new URL(
                              `api/repos/${encodeURIComponent(repo)}/runs/${encodeURIComponent(run.id)}/outputs/${encodeURIComponent(stage.stage)}/${encodeURIComponent(name)}`,
                              appRoot(),
                            ).toString();
                            const label = humanizeIdentifier(name);
                            if (committedRev && configuredPath) {
                              return (
                                <Link
                                  key={name}
                                  to={blobPath(repo, run.branch || committedRev, configuredPath)}
                                  className="btn btn-sm"
                                  title={name}
                                >
                                  {label}
                                </Link>
                              );
                            }
                            return (
                              <a key={name} href={rawHref} download className="btn btn-sm" title={name}>
                                {label}
                              </a>
                            );
                          })}
                        </div>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </section>
      )}

      {reportObj?.gates && reportObj.gates.length > 0 && (
        <section className="section-panel">
          <div className="section-panel-head">
            <span className="section-panel-title">Gates ({reportObj.gates.length})</span>
          </div>
          <div
            className={`gates-card-grid ${
              reportObj.gates.length % 3 === 0
                ? "gates-card-grid--cols-3"
                : reportObj.gates.length % 2 === 0
                  ? "gates-card-grid--cols-2"
                  : ""
            }`}
          >
            {reportObj.gates.map((gate) => {
              const status =
                gate.status === "pass" ||
                gate.status === "warn" ||
                gate.status === "fail" ||
                gate.status === "skipped"
                  ? gate.status
                  : "none";
              return (
                <div key={gate.name} className="gate-card" data-gate={gate.name}>
                  <div className="gate-row-head">
                    <span className="gate-name" title={gate.name}>
                      {humanizeIdentifier(gate.name)}
                    </span>
                    <GateStatus status={status} />
                  </div>
                  <div className="gate-detail">{humanizeSentence(gate.detail)}</div>
                </div>
              );
            })}
          </div>
        </section>
      )}

      <section className="section-panel">
        <div className="section-panel-head">
          <span className="section-panel-title">
            <Icon name="terminal" size={14} /> Run log ({visibleLogEvents.length} events)
          </span>
          {client.getRunLog && (
            <button
              type="button"
              className="btn btn-sm"
              onClick={() => setShowFullLog((v) => !v)}
            >
              {showFullLog ? "Stream events" : "Full raw log"}
            </button>
          )}
        </div>
        <div className="log-terminal">
          {showFullLog ? (
            <pre className="log-raw">{fullLog ?? "Loading full log…"}</pre>
          ) : visibleLogEvents.length === 0 ? (
            <div className="muted">Waiting for run events…</div>
          ) : (
            visibleLogEvents.map((ev, idx) => (
              <div key={ev.seq ?? idx} className={`log-line log-level-${ev.level}`}>
                <span className="log-ts">{ev.timestamp.slice(11, 19)}</span>{" "}
                <span className="log-tag">[{ev.level}]</span> {ev.message}
              </div>
            ))
          )}
          <div ref={logEndRef} />
        </div>
      </section>
    </div>
  );
};
