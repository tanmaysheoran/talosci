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
import {
  loadSavedTheme,
  saveTheme,
  THEME_LIST,
  THEMES,
  type ThemeId,
} from "./themes";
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
  const [themeId, setThemeId] = useState<ThemeId>(() => loadSavedTheme());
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
  const [auditLoading, setAuditLoading] = useState(false);
  const [metaLoading, setMetaLoading] = useState(true);
  const [actorFilter, setActorFilter] = useState<string>("");
  const [error, setError] = useState<string | null>(null);

  const activeTheme = THEMES[themeId];
  const anyLoading = metaLoading || diffLoading || dagLoading || auditLoading;

  useEffect(() => {
    document.documentElement.dataset.theme = themeId;
    saveTheme(themeId);
    const metaTheme = document.querySelector('meta[name="theme-color"]');
    if (metaTheme) {
      metaTheme.setAttribute("content", activeTheme.isLight ? "#f5f5f4" : "#0a0a0c");
    }
  }, [themeId, activeTheme.isLight]);

  const loadRepoMetadata = useCallback(async () => {
    setMetaLoading(true);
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
    } finally {
      setMetaLoading(false);
    }
  }, []);

  useEffect(() => {
    loadRepoMetadata();
  }, [loadRepoMetadata]);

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

  const refreshAudit = useCallback(() => {
    setAuditLoading(true);
    fetchAudit(actorFilter || undefined)
      .then(setAudit)
      .catch(() => {})
      .finally(() => setAuditLoading(false));
  }, [actorFilter]);

  useEffect(() => {
    if (view === "audit") refreshAudit();
  }, [view, refreshAudit]);

  const refOptions = [
    ...(status?.branches.map((b) => ({
      value: b.name,
      label: b.name,
    })) ?? []),
    ...(snapshots?.snapshots.slice(0, 12).map((s) => ({
      value: s.id,
      label: `${s.id.slice(0, 8)} · ${s.message.slice(0, 20)}`,
    })) ?? []),
  ];

  const handleSelectCompare = (b: string, h: string) => {
    setBaseRef(b);
    setHeadRef(h);
    setView("diff");
  };

  const handleSwapRefs = () => {
    if (staticDemo || !baseRef || !headRef) return;
    const prevBase = baseRef;
    setBaseRef(headRef);
    setHeadRef(prevBase);
  };

  return (
    <div className="app-shell">
      <div className={`top-progress-track ${anyLoading ? "is-active" : ""}`} aria-hidden="true">
        <div className="top-progress-bar" />
      </div>

      <header className="topbar">
        <div className="brand-group">
          <span className="brand-logo">
            <svg width="17" height="17" viewBox="0 0 20 20" fill="none" aria-hidden="true">
              <path
                d="M2.5 13.5C6.5 13.2 12.2 11.4 17.5 6.8C13.8 8.3 8.5 9.2 2.5 9.6V13.5Z"
                fill="currentColor"
              />
              <path
                d="M4.5 7.2C8.2 6.9 12.8 5.6 17.5 2.5C14.3 3.4 9.5 4.1 4.5 4.4V7.2Z"
                fill="currentColor"
                fillOpacity="0.48"
              />
            </svg>
            TalosCI
          </span>
          {status?.pipeline?.project?.name && (
            <>
              <span className="brand-sep">/</span>
              <span className="brand-repo">{status.pipeline.project.name}</span>
            </>
          )}
          {status?.pipeline?.project?.regulation_profile && (
            <span className="reg-tag">{status.pipeline.project.regulation_profile}</span>
          )}
          {staticDemo && <span className="reg-tag">Demo</span>}
        </div>

        <nav className="nav-tabs" aria-label="Workspace views">
          {(
            [
              ["diff", "Diff & Review"],
              ["dag", "Simulation DAG"],
              ["branches", "Branches"],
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

        <div className="topbar-right">
          <div className="ref-picker">
            <span className="ref-picker-label">Base</span>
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
          </div>

          <button
            type="button"
            className="btn btn-icon"
            onClick={handleSwapRefs}
            disabled={staticDemo}
            title="Swap base and head"
            aria-label="Swap base and head"
          >
            <svg width="13" height="13" viewBox="0 0 16 16" fill="none" aria-hidden="true">
              <path
                d="M3 5.5h10M10.5 3 13 5.5 10.5 8M13 10.5H3M5.5 8 3 10.5 5.5 13"
                stroke="currentColor"
                strokeWidth="1.35"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            </svg>
          </button>

          <div className="ref-picker">
            <span className="ref-picker-label">Head</span>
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

          <div className="theme-picker" title="Workspace theme">
            <span
              className="theme-swatch-dot"
              style={{ background: activeTheme.swatch }}
              aria-hidden="true"
            />
            <select
              className="theme-select"
              value={themeId}
              onChange={(e) => setThemeId(e.target.value as ThemeId)}
              aria-label="Color theme"
            >
              {THEME_LIST.map((t) => (
                <option key={t.id} value={t.id}>
                  {t.label}
                </option>
              ))}
            </select>
          </div>
        </div>
      </header>

      <main style={{ flex: "1 1 auto" }}>
        {error && (
          <div
            style={{
              padding: "10px 20px",
              borderBottom: "1px solid var(--status-fail-border)",
              background: "var(--status-fail-bg)",
              color: "var(--status-fail-ink)",
              fontSize: 12.5,
            }}
          >
            {error}
          </div>
        )}

        {view === "diff" && (
          <DiffReviewPage
            diff={diff}
            baseRef={baseRef}
            headRef={headRef}
            loading={diffLoading}
            theme={activeTheme}
          />
        )}
        {view === "dag" && <DagGraph dag={dag} loading={dagLoading} />}
        {view === "branches" && (
          <BranchesPage
            data={snapshots}
            loading={metaLoading}
            baseRef={baseRef}
            headRef={headRef}
            onSelectCompare={handleSelectCompare}
          />
        )}
        {view === "audit" && (
          <AuditLedgerPage
            audit={audit}
            loading={auditLoading}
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
