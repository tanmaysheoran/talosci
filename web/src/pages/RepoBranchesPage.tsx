import { useRepo } from "../app/RepoContext";
import { useSession } from "../app/SessionContext";
import { useTheme } from "../app/ThemeContext";
import { useNotice } from "../components/ui/Notice";
import { BranchActions } from "../viewers/review/BranchActions";
import { BranchesPage } from "./BranchesPage";
import { LockSection } from "./refs/LockSection";
import { PendingMergePanel } from "./refs/PendingMergePanel";
import { usePendingMerges } from "./refs/usePendingMerges";
import { RecoveryHistory, ReleaseTags } from "./ReleaseHistory";

export function RepoBranchesPage() {
  const { client, mode, staticDemo } = useSession();
  const { theme } = useTheme();
  const { repo, snapshots, branches, defaultBase, defaultHead, role, canWrite, version, refresh, loading } = useRepo();
  const notify = useNotice();
  const mutable = canWrite && !staticDemo && Boolean(client.mutate);
  const { merges, error } = usePendingMerges(mutable);
  const pendingBranches = new Set(merges.flatMap(({ branch, merge }) => {
    const source = merge.source_branch ?? branches.find(({ target }) => target === merge.source)?.name;
    return source ? [branch, source] : [branch];
  }));

  return (
    <div className="gh-page">
      <BranchesPage
        data={snapshots}
        loading={loading}
        pendingBranches={pendingBranches}
        attention={<>
          {error && <p role="alert" className="form-error refs-note">Could not check for pending merges. {error}</p>}
          {merges.map(({ branch, merge }) => (
            <section key={branch} className="section-panel account-form" aria-label={`Pending merge into ${branch}`}>
              <h2 className="section-panel-title">
                Pending merge into {branch}{merge.source_branch ? ` from ${merge.source_branch}` : ""}
              </h2>
              <PendingMergePanel client={client} repo={repo} theme={theme} branch={branch} pending={merge}
                refreshMetadata={refresh} onNotice={notify} />
            </section>
          ))}
        </>}
        operations={mutable && (
          <BranchActions
            client={client}
            repo={repo}
            theme={theme}
            branches={branches}
            comparison={{ base: defaultBase, head: defaultHead }}
            version={version}
            role={role}
            mode={mode}
            refreshMetadata={refresh}
            hasBranchList
          />
        )}
        tags={!staticDemo && client.repoData && <ReleaseTags />}
        locks={!staticDemo && <LockSection />}
        recovery={!staticDemo && client.repoData && <RecoveryHistory />}
      />
    </div>
  );
}
