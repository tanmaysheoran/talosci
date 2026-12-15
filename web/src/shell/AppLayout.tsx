import React, { useMemo, useState } from "react";
import { Link, Outlet, useNavigate } from "react-router";
import { accountSettingsPath, dashboardPath, newProjectPath, repoPath } from "../app/paths";
import { useSession } from "../app/SessionContext";
import { useTheme } from "../app/ThemeContext";
import { Icon } from "../components/ui/Icon";
import { THEME_LIST, type ThemeId } from "../themes";

export const AppLayout: React.FC = () => {
  const { session, mode, staticDemo, projects, projectsLoading, onLogout } = useSession();
  const { themeId, theme, setThemeId } = useTheme();
  const navigate = useNavigate();
  const [query, setQuery] = useState("");
  const [searchOpen, setSearchOpen] = useState(false);
  const [logoutError, setLogoutError] = useState("");

  const matches = useMemo(() => {
    const trimmed = query.trim().toLowerCase();
    if (!trimmed) return projects.slice(0, 8);
    return projects.filter(
      (p) =>
        p.name.toLowerCase().includes(trimmed)
        || (p.description ?? "").toLowerCase().includes(trimmed)
        || (p.regulation_profile ?? "").toLowerCase().includes(trimmed),
    ).slice(0, 8);
  }, [projects, query]);

  return (
    <div className="gh-shell">
      <div className={`top-progress-track ${projectsLoading ? "is-active" : ""}`} aria-hidden="true">
        <div className="top-progress-bar" />
      </div>

      <header className="gh-header">
        <div className="gh-header-inner">
          <div className="gh-header-left">
            <Link to={dashboardPath()} className="brand-logo gh-brand-link" aria-label="TalosCI home">
              <span className="brand-mark" title="TalosCI">
                <svg width="18" height="18" viewBox="0 0 20 20" fill="none" aria-hidden="true">
                  <path d="M2.5 13.5C6.5 13.2 12.2 11.4 17.5 6.8C13.8 8.3 8.5 9.2 2.5 9.6V13.5Z" fill="currentColor" />
                  <path d="M4.5 7.2C8.2 6.9 12.8 5.6 17.5 2.5C14.3 3.4 9.5 4.1 4.5 4.4V7.2Z" fill="currentColor" fillOpacity="0.48" />
                </svg>
              </span>
              <span className="brand-wordmark">TalosCI</span>
            </Link>
            {staticDemo && <span className="reg-tag">Demo</span>}
          </div>

          {!staticDemo && (
            <div className="gh-search-wrap">
              <div className="gh-search-box">
                <Icon name="search" size={14} />
                <input
                  type="search"
                  className="gh-search-input"
                  placeholder="Jump to project…"
                  aria-label="Search projects"
                  value={query}
                  onFocus={() => setSearchOpen(true)}
                  onBlur={() => setTimeout(() => setSearchOpen(false), 150)}
                  onChange={(event) => {
                    setQuery(event.target.value);
                    setSearchOpen(true);
                  }}
                  onKeyDown={(event) => {
                    if (event.key === "Enter" && matches[0]) {
                      event.preventDefault();
                      setSearchOpen(false);
                      setQuery("");
                      void navigate(repoPath(matches[0].id));
                    } else if (event.key === "Escape") {
                      setSearchOpen(false);
                    }
                  }}
                />
              </div>
              {searchOpen && matches.length > 0 && (
                <div className="gh-search-menu" role="listbox" aria-label="Matching projects">
                  {matches.map((project) => (
                    <button
                      key={project.id}
                      type="button"
                      className="gh-search-item"
                      onMouseDown={(event) => {
                        event.preventDefault();
                        setSearchOpen(false);
                        setQuery("");
                        void navigate(repoPath(project.id));
                      }}
                    >
                      <span className="gh-search-name">{project.name}</span>
                      {project.regulation_profile && (
                        <span className="pill">{project.regulation_profile}</span>
                      )}
                    </button>
                  ))}
                </div>
              )}
            </div>
          )}

          <div className="gh-header-right">
            {!staticDemo && (
              <Link to={newProjectPath()} className="btn btn-sm btn-primary">
                <Icon name="plus" size={14} />
                <span>{mode === "local" ? "Open" : "New"}</span>
              </Link>
            )}

            <div className="theme-picker" title="Workspace theme">
              <Icon name={theme.isLight ? "sun" : "moon"} size={15} />
              <select
                className="theme-select"
                value={themeId}
                aria-label="Color theme"
                onChange={(event) => setThemeId(event.target.value as ThemeId)}
              >
                {THEME_LIST.map(({ id, label }) => (
                  <option key={id} value={id}>{label}</option>
                ))}
              </select>
            </div>

            {session?.mode === "server" && (
              <>
                <Link to={accountSettingsPath()} className="btn btn-sm" title={`Signed in as ${session.user.username}`}>
                  <Icon name="user" size={14} />
                  <span className="gh-hide-xs">{session.user.username}</span>
                </Link>
                {onLogout && (
                  <button
                    type="button"
                    className="btn btn-sm"
                    onClick={() => void onLogout().catch((err: Error) => setLogoutError(err.message))}
                  >
                    Sign out
                  </button>
                )}
              </>
            )}
          </div>
        </div>
      </header>

      {logoutError && (
        <div className="workspace-error" role="alert">
          {logoutError}
        </div>
      )}

      <main className="gh-main">
        <Outlet />
      </main>
    </div>
  );
};
