import type { ReactNode } from "react";
import type { SnapshotsPayload } from "../types";
import { BranchTable } from "./refs/BranchTable";
import { SnapshotTable } from "./refs/SnapshotTable";

interface BranchesPageProps {
  data: SnapshotsPayload | null;
  loading: boolean;
  pendingBranches: ReadonlySet<string>;
  attention?: ReactNode;
  operations?: ReactNode;
  tags?: ReactNode;
  locks?: ReactNode;
  recovery?: ReactNode;
}

export function BranchesPage({ data, loading, pendingBranches, attention, operations, tags, locks, recovery }: BranchesPageProps) {
  if (!data) {
    return (
      <div className="page-container">
        <section className="section-panel">
          <div className="section-panel-head">
            <span className="refs-head-tools">
              <span className="spinner" />
              <span className="section-panel-title">Loading branches and snapshots…</span>
            </span>
          </div>
          <div className="refs-skeleton">
            <span className="skeleton" />
            <span className="skeleton" />
            <span className="skeleton" />
          </div>
        </section>
      </div>
    );
  }

  return (
    <div className={`page-container surface-updatable ${loading ? "is-loading" : ""}`}>
      {attention}
      <BranchTable branches={data.branches} snapshots={data.snapshots} pendingBranches={pendingBranches} />
      {operations}
      {tags}
      {locks}
      <SnapshotTable entries={data.snapshots} title="Snapshot history" storageKey="branch-history" />
      {recovery}
    </div>
  );
}
