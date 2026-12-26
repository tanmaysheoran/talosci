import React, { useEffect, useId, useMemo, useRef, useState } from "react";
import { Link } from "react-router";
import { accountSettingsPath, newProjectPath } from "../../app/paths";
import { useSession } from "../../app/SessionContext";
import { useTheme } from "../../app/ThemeContext";
import { Icon } from "../../components/ui/Icon";
import { hasOpenLayer } from "../../core/layers";
import { comboLabel, useShortcut } from "../../core/shortcuts";
import { THEME_LIST } from "../../themes";
import { useJumpRepo } from "./JumpContext";
import { fileRecents, projectRecents, readRecent } from "./recents";
import { buildJumpGroups, type JumpItem } from "./results";
import { useRepoFiles } from "./useRepoFiles";

export const JumpBox: React.FC<{ onShortcuts: () => void }> = ({ onShortcuts }) => {
  const { session, mode, projects } = useSession();
  const { themeId, setThemeId } = useTheme();
  const repo = useJumpRepo();
  const [query, setQuery] = useState("");
  const [open, setOpen] = useState(false);
  const [filesOnly, setFilesOnly] = useState(false);
  const [activeId, setActiveId] = useState("");
  const input = useRef<HTMLInputElement>(null);
  const list = useRef<HTMLDivElement>(null);
  const returnTo = useRef<HTMLElement | null>(null);
  const baseId = useId();
  const { files, loading, failed } = useRepoFiles(repo, open);

  const recent = useMemo(
    () => ({
      files: open && repo ? readRecent(fileRecents(repo.repo)) : [],
      projects: open ? readRecent(projectRecents()) : [],
    }),
    [open, repo],
  );

  const actions = useMemo<JumpItem[]>(() => [
    { id: "new", label: mode === "local" ? "Open project" : "New project", to: newProjectPath() },
    ...THEME_LIST.filter(({ id }) => id !== themeId).map(({ id, label }) => ({
      id: `theme:${id}`, label: `Switch theme to ${label}`, run: () => setThemeId(id),
    })),
    { id: "shortcuts", label: "Keyboard shortcuts", run: onShortcuts },
    ...(session?.mode === "server"
      ? [{ id: "account", label: "Account settings", to: accountSettingsPath() }]
      : []),
  ], [mode, themeId, setThemeId, onShortcuts, session?.mode]);

  const groups = useMemo(
    () => open
      ? buildJumpGroups({
        query, filesOnly, repo, files, projects, actions,
        recentFiles: recent.files, recentProjects: recent.projects,
      })
      : [],
    [open, query, filesOnly, repo, files, projects, actions, recent],
  );
  const items = groups.flatMap((group) => group.items);
  const active = Math.max(0, items.findIndex(({ id }) => id === activeId));
  const expanded = items.length > 0;
  const optionId = (index: number) => `${baseId}-option-${index}`;

  useEffect(() => {
    if (expanded) document.getElementById(optionId(active))?.scrollIntoView({ block: "nearest" });
  }, [active, expanded, query]);

  const close = () => {
    setOpen(false);
    setFilesOnly(false);
    setQuery("");
    setActiveId("");
  };

  const summon = (onlyFiles: boolean) => {
    if (hasOpenLayer()) return;
    const from = document.activeElement;
    if (from !== input.current) returnTo.current = from instanceof HTMLElement ? from : null;
    setFilesOnly(onlyFiles);
    setActiveId("");
    setOpen(true);
    input.current?.focus();
    input.current?.select();
  };
  useShortcut("mod+k", "Jump to file, page or project", () => summon(false));
  useShortcut("t", "Jump to file", () => summon(true), repo !== null);

  const finish = () => {
    close();
    returnTo.current = null;
    input.current?.blur();
  };

  const run = (item: JumpItem) => {
    finish();
    item.run?.();
  };

  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.nativeEvent.isComposing) return;
    if (event.key === "ArrowDown" || event.key === "ArrowUp") {
      event.preventDefault();
      if (!open) setOpen(true);
      if (items.length === 0) return;
      const step = event.key === "ArrowDown" ? 1 : -1;
      setActiveId(items[(active + step + items.length) % items.length].id);
    } else if (event.key === "Enter") {
      event.preventDefault();
      const element = expanded ? document.getElementById(optionId(active)) : null;
      if (!element) return;
      if ((event.ctrlKey || event.metaKey) && element instanceof HTMLAnchorElement) {
        window.open(element.href, "_blank", "noopener");
        finish();
      } else {
        element.click();
      }
    } else if (event.key === "Escape") {
      event.preventDefault();
      if (query) {
        setQuery("");
        setActiveId("");
        return;
      }
      close();
      const back = returnTo.current;
      returnTo.current = null;
      if (back?.isConnected && back !== document.body) back.focus();
      else input.current?.blur();
    }
  };

  let index = -1;
  return (
    <div className="gh-search-wrap">
      <div className="gh-search-box">
        <Icon name="search" size={14} />
        <input
          ref={input}
          type="search"
          className="gh-search-input"
          role="combobox"
          aria-label="Jump to"
          aria-expanded={expanded}
          aria-controls={expanded ? `${baseId}-list` : undefined}
          aria-activedescendant={expanded ? optionId(active) : undefined}
          aria-autocomplete="list"
          autoComplete="off"
          spellCheck={false}
          placeholder={filesOnly ? "Jump to file…" : repo ? "Jump to…" : "Jump to project…"}
          value={query}
          onFocus={() => setOpen(true)}
          onClick={() => setOpen(true)}
          onBlur={close}
          onChange={(event) => {
            setQuery(event.target.value);
            setActiveId("");
            setOpen(true);
          }}
          onKeyDown={onKeyDown}
        />
        <kbd className="jump-hint" aria-hidden="true">{comboLabel("mod+k")}</kbd>
      </div>
      {open && (expanded || loading || failed) && (
        <div className="gh-search-menu jump-menu" onMouseDown={(event) => event.preventDefault()}>
          {expanded && (
            <div ref={list} id={`${baseId}-list`} className="jump-list" role="listbox" aria-label="Jump results">
              {groups.map((group) => (
                <div key={group.id} role="group" aria-labelledby={`${baseId}-${group.id}`}>
                  <div id={`${baseId}-${group.id}`} className="menu-heading" role="presentation">{group.label}</div>
                  {group.items.map((item) => {
                    index += 1;
                    const at = index;
                    const props = {
                      id: optionId(at),
                      role: "option",
                      "aria-selected": at === active,
                      tabIndex: -1,
                      className: "jump-option",
                      title: item.label,
                      onPointerMove: () => setActiveId(item.id),
                    };
                    const body = (
                      <>
                        <span className={`jump-label${item.mono ? " mono" : ""}`}>{item.label}</span>
                        {item.detail && <span className="jump-detail mono">{item.detail}</span>}
                        {item.pill && <span className="pill">{item.pill}</span>}
                      </>
                    );
                    return item.to ? (
                      <Link
                        key={item.id}
                        {...props}
                        to={item.to}
                        onClick={(event) => {
                          if (!event.ctrlKey && !event.metaKey && !event.shiftKey) finish();
                        }}
                      >
                        {body}
                      </Link>
                    ) : (
                      <div key={item.id} {...props} onClick={() => run(item)}>{body}</div>
                    );
                  })}
                </div>
              ))}
            </div>
          )}
          {(loading || failed) && (
            <div className="menu-heading" role="status">
              {loading ? "Loading files…" : "Could not load files."}
            </div>
          )}
        </div>
      )}
    </div>
  );
};
