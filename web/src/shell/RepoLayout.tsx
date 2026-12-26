import React from "react";
import { Link, NavLink, Outlet, useLocation, useParams } from "react-router";
import {
  actionsPath,
  auditPath,
  branchesPath,
  comparePath,
  dashboardPath,
  pullsPath,
  repoPath,
  repoSettingsPath,
} from "../app/paths";
import { usePlugin } from "../app/PluginsContext";
import { RepoProvider, useRepo } from "../app/RepoContext";
import { useSession } from "../app/SessionContext";
import { Icon, type IconName } from "../components/ui/Icon";
import { humanizeProfile } from "../core/formatLabel";
import { useRepoJump } from "./jump/useRepoJump";

const RepoShell: React.FC = () => {
  const { staticDemo, mode } = useSession();
  const {
    repo,
    project,
    status,
    defaultBase,
    defaultHead,
    role,
    isRepoAdmin,
    loading,
    error,
  } = useRepo();
  const { ReplayViewer } = usePlugin("lapsim");
  const location = useLocation();

  const repoName = project?.name ?? status?.pipeline?.project.name ?? repo;
  const regProfile = status?.pipeline?.project.regulation_profile ?? project?.regulation_profile;
  const compareHref = comparePath(
    repo,
    defaultBase || "HEAD",
    defaultHead || "HEAD",
    staticDemo && ReplayViewer ? "replay" : undefined,
  );

  const prefix = repoPath(repo);
  const rel = location.pathname.startsWith(prefix)
    ? location.pathname.slice(prefix.length)
    : "";

  const isCodeActive = rel === "" || rel === "/" || rel.startsWith("/tree/") || rel.startsWith("/blob/") || rel.startsWith("/commits");
  const isCompareActive = rel.startsWith("/compare");
  const isPullsActive = rel.startsWith("/pulls");
  const isActionsActive = rel.startsWith("/actions");
  const isBranchesActive = rel.startsWith("/branches");
  const isAuditActive = rel.startsWith("/audit");
  const isSettingsActive = rel.startsWith("/settings");

  const tabs: { to: string; label: string; icon: IconName; active: boolean; hidden?: boolean }[] = [
    { to: repoPath(repo), label: "Code", icon: "code", active: isCodeActive, hidden: staticDemo },
    { to: pullsPath(repo), label: "Pulls", icon: "branch", active: isPullsActive, hidden: staticDemo },
    { to: compareHref, label: "Compare", icon: "diff", active: isCompareActive },
    { to: actionsPath(repo), label: "Actions", icon: "play", active: isActionsActive, hidden: staticDemo },
    { to: branchesPath(repo), label: "Branches", icon: "branch", active: isBranchesActive },
    { to: auditPath(repo), label: "Audit", icon: "activity", active: isAuditActive },
    {
      to: repoSettingsPath(repo),
      label: "Settings",
      icon: "settings",
      active: isSettingsActive,
      hidden: staticDemo || !isRepoAdmin,
    },
  ];

  useRepoJump(tabs.filter((t) => !t.hidden).map(({ label, to }) => ({ label, to })), compareHref);

  return (
    <div className="repo-shell">
      <div className={`top-progress-track ${loading ? "is-active" : ""}`} aria-hidden="true">
        <div className="top-progress-bar" />
      </div>

      <section className="repo-header">
        <div className="repo-header-inner">
          <div className="repo-title-row">
            <div className="repo-breadcrumb">
              {!staticDemo && (
                <>
                  <Link to={dashboardPath()} className="repo-crumb-muted">Projects</Link>
                  <span className="repo-crumb-sep" aria-hidden="true">/</span>
                </>
              )}
              <Link to={staticDemo ? compareHref : repoPath(repo)} className="repo-title-link">
                {repoName}
              </Link>
              {role && mode === "server" && <span className="pill">{role}</span>}
              {regProfile && (
                <span className="reg-tag" title={regProfile}>
                  {humanizeProfile(regProfile)}
                </span>
              )}
            </div>
            {project?.description && (
              <p className="repo-description">{project.description}</p>
            )}
          </div>

          <nav className="repo-tabs" aria-label="Repository sections">
            {tabs.filter((t) => !t.hidden).map((tab) => (
              <NavLink
                key={tab.label}
                to={tab.to}
                className={`repo-tab${tab.active ? " is-active" : ""}`}
                aria-current={tab.active ? "page" : undefined}
              >
                <Icon name={tab.icon} size={15} />
                <span>{tab.label}</span>
              </NavLink>
            ))}
          </nav>
        </div>
      </section>

      {error && (
        <div className="workspace-error" role="alert">
          {error}
        </div>
      )}

      <div className="repo-body">
        <Outlet />
      </div>
    </div>
  );
};

export const RepoLayout: React.FC = () => {
  const { repo = "" } = useParams();
  return (
    <RepoProvider repo={repo}>
      <RepoShell />
    </RepoProvider>
  );
};
