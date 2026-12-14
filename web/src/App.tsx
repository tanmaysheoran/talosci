import React, { useCallback, useEffect, useState } from "react";
import {
  fetchAudit,
  fetchDag,
  fetchDiff,
  fetchSnapshots,
  fetchStatus,
  initApiMode,
} from "./api";
import { DagGraph } from "./components/DagGraph";
import { AuditLedgerPage } from "./pages/AuditLedgerPage";
import { BranchesPage } from "./pages/BranchesPage";
import { DiffReviewPage } from "./pages/DiffReviewPage";
import type {
  AuditPayload,
  DagPayload,
  EnrichedDiffPayload,
  RepoStatusPayload,
  SnapshotsPayload,
} from "./types";

type ViewId = "diff" | "dag" | "branches" | "audit";

export const App: React.FC = () => {
  const [view, setView] = useState<ViewId>("diff");
  const [staticDemo, setStaticDemo] = useState(false);
  const [status, setStatus] = useState<RepoStatusPayload | null>(null);
  const [snapshots, setSnapshots] = useState<SnapshotsPayload | null>(null);
  const [baseRef, setBaseRef] = useState<string>("");
  const [headRef, setHeadRef] = useState<string>("");
  const [diff, setDiff] = useState<EnrichedDiffPayload | null>(null);
  const [diffLoading, setDiffLoading] = useState(false);
  const [dag, setDag] = useState<DagPayload | null>(null);
  const [dagLoading, setDagLoading] = useState(false);
  const [audit, setAudit] = useState<AuditPayload | null>(null);
  const [actorFilter, setActorFilter] = useState<string>("");
  const [error, setError] = useState<string | null>(null);

  const loadRepoMetadata = useCallback(async () => {
    try {
      const modeInfo = await initApiMode();
      setStaticDemo(modeInfo.staticDemo);
      const [st, snaps] = await Promise.all([fetchStatus(), fetchSnapshots(50)]);
      setStatus(st);
      setSnapshots(snaps);

      if (modeInfo.defaultBase && modeInfo.defaultHead) {
        setBaseRef((prev) => prev || modeInfo.defaultBase!);
        setHeadRef((prev) => prev || modeInfo.defaultHead!);
      } else {
        const branches = st.branches ?? [];
        const mainBr = branches.find((b) => b.name === "main")?.name;
        const curBr = st.status.branch ?? branches[0]?.name;
        const otherBr = branches.find((b) => b.name !== mainBr)?.name;

        if (mainBr && otherBr) {
          setBaseRef((prev) => prev || mainBr);
          setHeadRef((prev) => prev || (curBr && curBr !== mainBr ? curBr : otherBr));
        } else if (snaps.snapshots.length >= 2) {
          setBaseRef((prev) => prev || snaps.snapshots[1].id);
          setHeadRef((prev) => prev || snaps.snapshots[0].id);
        } else if (snaps.snapshots.length === 1) {
          setBaseRef((prev) => prev || snaps.snapshots[0].id);
          setHeadRef((prev) => prev || snaps.snapshots[0].id);
        }
      }
      setError(null);
    } catch (err) {
      setError(err instanceof Error ? err.message : "Failed to connect to TalosCI backend");
    }
  }, []);

  useEffect(() => {
    loadRepoMetadata();
  }, [loadRepoMetadata]);

  // Fetch diff whenever Base/Head changes
  useEffect(() => {
    if (!baseRef || !headRef) return;
    let cancelled = false;
    setDiffLoading(true);
    fetchDiff(baseRef, headRef)
      .then((d) => {
        if (!cancelled) {
          setDiff(d);
          setError(null);
        }
      })
      .catch((err) => {
        if (!cancelled) setError(err instanceof Error ? err.message : "Failed to load diff");
      })
      .finally(() => {
        if (!cancelled) setDiffLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [baseRef, headRef]);

  // Fetch DAG when headRef changes or DAG tab selected
  useEffect(() => {
    if (!headRef || view !== "dag") return;
    let cancelled = false;
    setDagLoading(true);
    fetchDag(headRef)
      .then((d) => {
        if (!cancelled) setDag(d);
      })
      .finally(() => {
        if (!cancelled) setDagLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [headRef, view]);

  // Fetch Audit ledger when audit tab active or actor filter changes
  const refreshAudit = useCallback(() => {
    fetchAudit(actorFilter || undefined)
      .then(setAudit)
      .catch(() => {});
  }, [actorFilter]);

  useEffect(() => {
    if (view === "audit") refreshAudit();
  }, [view, refreshAudit]);

  const refOptions = [
    ...(status?.branches.map((b) => ({
      value: b.name,
      label: `branch: ${b.name} (${b.target.slice(0, 8)})`,
    })) ?? []),
    ...(snapshots?.snapshots.slice(0, 12).map((s) => ({
      value: s.id,
      label: `snap: ${s.id.slice(0, 10)} — ${s.message.slice(0, 32)}`,
    })) ?? []),
  ];

  const handleSelectCompare = (b: string, h: string) => {
    setBaseRef(b);
    setHeadRef(h);
    setView("diff");
  };

  return (
    <div className="app-shell">
      <header className="topbar">
        <div className="brand-group">
          <div className="brand-mark">TC</div>
          <div>
            <div className="brand-title">
              TalosCI{" "}
              {status?.pipeline?.project?.name && (
                <span style={{ color: "#94a3b8", fontWeight: 400 }}>
                  / {status.pipeline.project.name}
                </span>
              )}
            </div>
            <div className="brand-sub mono">
              {status?.pipeline?.project?.regulation_profile ?? "Engineering VCS"} ·{" "}
              {staticDemo ? "Interactive 3D Static Demo" : `branch ${status?.status.branch ?? "HEAD"}`}
            </div>
          </div>
          {staticDemo && <span className="badge badge-info">STATIC 3D DEMO</span>}
        </div>

        <nav className="nav-tabs" aria-label="Primary Views">
          {(
            [
              ["diff", "Diff & Review"],
              ["dag", "Simulation DAG"],
              ["branches", "Branches & Snapshots"],
              ["audit", "Compute & Audit"],
            ] as Array<[ViewId, string]>
          ).map(([id, label]) => (
            <button
              key={id}
              type="button"
              className={`nav-tab ${view === id ? "active" : ""}`}
              onClick={() => setView(id)}
            >
              {label}
            </button>
          ))}
        </nav>

        <div className="ref-bar">
          <span style={{ fontSize: 11, color: "#64748b" }} className="mono">
            BASE
          </span>
          <select
            className="ref-select"
            value={baseRef}
            onChange={(e) => setBaseRef(e.target.value)}
            aria-label="Base revision"
            disabled={staticDemo}
          >
            {refOptions.map((o) => (
              <option key={`b-${o.value}`} value={o.value}>
                {o.label}
              </option>
            ))}
          </select>
          <span style={{ color: "#64748b" }}>→</span>
          <span style={{ fontSize: 11, color: "#38bdf8" }} className="mono">
            HEAD
          </span>
          <select
            className="ref-select"
            value={headRef}
            onChange={(e) => setHeadRef(e.target.value)}
            aria-label="Head revision"
            disabled={staticDemo}
          >
            {refOptions.map((o) => (
              <option key={`h-${o.value}`} value={o.value}>
                {o.label}
              </option>
            ))}
          </select>
        </div>
      </header>

      <main className="main-content">
        {error && (
          <div className="card" style={{ borderColor: "rgba(239,68,68,0.45)" }}>
            <div className="card-body" style={{ color: "#fca5a5" }}>
              {error}
            </div>
          </div>
        )}

        {view === "diff" && (
          <DiffReviewPage
            diff={diff}
            baseRef={baseRef}
            headRef={headRef}
            loading={diffLoading}
          />
        )}
        {view === "dag" && <DagGraph dag={dag} loading={dagLoading} />}
        {view === "branches" && (
          <BranchesPage
            data={snapshots}
            baseRef={baseRef}
            headRef={headRef}
            onSelectCompare={handleSelectCompare}
          />
        )}
        {view === "audit" && (
          <AuditLedgerPage
            audit={audit}
            actorFilter={actorFilter}
            onActorFilterChange={setActorFilter}
            onRefresh={() => {
              loadRepoMetadata();
              refreshAudit();
            }}
          />
        )}
      </main>
    </div>
  );
};

export default App;
