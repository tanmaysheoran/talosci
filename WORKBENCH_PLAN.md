# TalosCI Workbench & Server Plan

> Extends [`PLAN.md`](./PLAN.md). Decided 2026-12-14. This plan deliberately overrides the
> `PLAN.md` §6 guardrail "no multi-tenant auth before Phase 5 ships": the workbench and the
> self-hosted server are now part of the launch scope.

## 1. Goal

Turn `talos ui` from a four-view review page for one repo into the single interface for Talos:

1. **Replay** — play back stored run data in the browser to show how two branches differ.
2. **Self-hosted server** — `talos serve`: many repos, user accounts, login, per-user compute
   accounting, `talos push/pull` over HTTP.
3. **Workbench** — open any project, browse files at any ref, multiple tabs, branches, changes,
   editing, all extensible through a plugin registry.

## 2. Decisions

| Topic | Decision |
|---|---|
| Shell | GitHub-style React SPA (`react-router` 8, Data mode: `createBrowserRouter` on server, `createHashRouter` for static demo). Replaced the earlier `dockview` shell while reusing viewers and pages. |
| VS Code | Possible later as an extension that reuses our viewers. Not in this plan. |
| Replay | Playback of stored traces only. No re-simulation, no WASM. Two refs (base vs head) from the existing diff payload. |
| Text editor | CodeMirror 6. |
| Uploads & Models | Multipart file/folder/zip uploads (`POST /api/repos/{repo}/uploads`), STL normalization, and Model Analysis (`GET /api/repos/{repo}/models/analysis`) with legality margins and 3D overlay. |
| Actions & CFD | Persistent per-repo run store (`.talos/workbench/runs.sqlite`), cancellation, batched live logs, and opt-in hardened Docker execution (`--allow-docker-workers`) for STL CFD and uploaded OpenFOAM case directories. |
| Accounts | Users, login, roles, per-user ATR accounting; any signed-in user may create a project and becomes its admin. |
| Sign-up | None. Admins create users. No invites, no open registration. |
| Plugins | Extension points defined now; plugins compiled in. Runtime loading later, same contract. |
| Local mode | Same app as the server, auth off, with a recent-projects list and open-by-path. |

## 3. Starting point (verified in the code)

- `python/talos_ci/server/app.py`: `create_app` closes over one repo root. No auth. CORS is `*`
  with credentials. No file, tree or write endpoints.
- `/api/run` runs the whole pipeline, then publishes logs. `run_pipeline` has no event callback.
  It runs in the repo's real working tree, as does the MCP sweep (`checkout --force`).
- `web/src/App.tsx`: no router, four fixed views, all state at the top. `DiffReviewPage` and
  others call `api.ts` module functions directly.
- `web/src/api.ts`: module-level static-demo switch; the GitHub Pages demo depends on it.
- `TraceDiffPoint` already has `x_m`, `y_m`, `base_time_s`, `head_time_s`, speeds and g values:
  enough for replay with no backend change.
- `TalosRepository` already exposes `snapshot_tree`, `read_snapshot_file`, `branch_create`,
  `branch_delete`, `merge`, `resolve`, `lock`, `unlock`, `commit`.
- Remote sync in `python/talos_ci/remote/s3.py` is written against a small backend shape
  (`exists/get/put/get_ref/put_ref`). It calls `exists` once per key and `put_ref` is not atomic.
- The audit ledger already stores and hashes `actor_id`; `run_pipeline` already accepts it.
- Workers are a hardcoded dict in `python/talos_ci/workers/__init__.py`, with a pinned solver
  digest per worker used for cache keys.
- Protected branches are enforced only inside the MCP server.

## 4. Architecture

### 4.1 One app, two modes

`talos ui` and `talos serve` build the same FastAPI app from a `ServerSettings` object.

| | Local (`talos ui`) | Server (`talos serve --data DIR`) |
|---|---|---|
| Repos | Recent-projects registry in `~/.config/talos/projects.json`; open any path | Only repos under `DIR/repos/` |
| Auth | Off; implicit `local` user | Required |
| Bind | `127.0.0.1` by default | Configurable |
| Working tree | The user's real one; "Changes" = `talos status` | None; runs use scratch workspaces |
| Server DB | None | `DIR/server.sqlite` |

Open-by-path is refused unless the app is in local mode.

### 4.2 API layout

Everything moves under a repo scope; the old single-repo routes are removed, not aliased.

```
/api/health
/api/session                      GET current user + mode, POST login, DELETE logout
/api/projects                     GET list, POST register (local: path; server: create)
/api/repos/{repo}/status | snapshots | diff | dag | audit | report | mesh/preview
/api/repos/{repo}/tree?rev=       file tree at a ref
/api/repos/{repo}/file?rev=&path= raw bytes + detected kind
/api/repos/{repo}/branches        POST create, DELETE
/api/repos/{repo}/commits         POST {branch, parent, changes[], message}
/api/repos/{repo}/merge | resolve | locks
/api/repos/{repo}/runs            POST start, GET list, GET {id}
/ws/repos/{repo}/runs/{id}        live events for one run
/api/admin/users | tokens | usage
/v1/repos/{repo}/chunks/missing | chunks/{hash} | objects/{hash} | layouts/{hash} | refs
```

`server/app.py` is split into routers: `repos`, `files`, `writes`, `runs`, `auth`, `admin`, `sync`.

### 4.3 Frontend

```
web/src/
  core/        ApiClient interface, HttpApiClient, StaticBundleClient, router, registry
  shell/       Workbench, ProjectSwitcher, Sidebar, TabDock, StatusBar, Login
  viewers/     one folder per viewer, each registered through the registry
  plugins/     index.ts — the list of compiled-in plugins
```

- **`ApiClient`** is an interface passed through React context. `HttpApiClient` talks to a server;
  `StaticBundleClient` serves `demo-data.json`. This replaces the module-level switch in `api.ts`
  and keeps the Pages demo working.
- **Viewers are host-agnostic**: they receive `{ client, repo, resource, theme }` as props and
  touch no global state. This is what makes a later VS Code webview possible.
- **Routing**: URLs encode project, base/head refs and open tabs, so any view can be linked.

### 4.4 Extension points

Frontend, in `core/registry.ts`:

```ts
registerViewer({ id, title, match(resource), component })   // file or resource → tab content
registerTabType({ id, title, component })                   // non-file tabs: diff, DAG, audit, replay
registerSidebarPanel({ id, title, icon, component })
registerCommand({ id, title, run })
```

All built-in views register through these same calls. Several viewers may match one resource
(for example CodeMirror and the semantic diff for YAML); the tab offers a switch.

Python, through package entry points:

| Group | Replaces |
|---|---|
| `talos_ci.workers` | The hardcoded dict. Each entry still declares its solver digest without importing the heavy module. |
| `talos_ci.remote_backends` | URL-scheme dispatch for `file`, `s3`, `http(s)`. |
| `talos_ci.auth_providers` | Password provider now; OIDC can be added later. |

### 4.5 Accounts and accounting

- **Server DB** (`server.sqlite`, stdlib `sqlite3`): `users`, `sessions`, `tokens`,
  `repo_members`, `quotas`.
- **Passwords**: argon2 (`argon2-cffi`).
- **Browser**: httpOnly session cookie, `SameSite=Lax`, plus a required custom header on writes.
  CORS `*` is removed.
- **CLI and MCP**: personal access tokens, stored hashed. `talos login <url>` saves one to
  `~/.config/talos/credentials`.
- **Roles**: server `admin`; per repo `read`, `write`, `admin`.
- **Bootstrap**: `talos server user add --admin` on the host. No sign-up route exists.
- **Accounting**: every run and commit records the username as ledger `actor_id`. No ledger
  schema change is needed. The usage page sums ATR units by user and by repo; optional quotas
  per user and per repo are checked before a run starts.
- **Branch protection** moves from the MCP server into a shared check used by the API, the sync
  endpoints and MCP.

### 4.6 Runs

- `run_pipeline` gains an `on_event` callback (stage started, cache hit, computed, gate result,
  log line, done).
- A job manager owns a queue, a small worker pool and per-run event history. The WebSocket
  replays history and then streams.
- Each run executes in an isolated workspace, never in a shared working tree.

**Open risk — isolated workspaces.** I have not confirmed how to materialise a snapshot into a
scratch directory that shares the server repo's object store and writes derivations and ledger
events back to it. M5 starts with a spike on this. Fallback: one run at a time per repo, guarded
by a lock, in the server repo's own working tree.

### 4.7 HTTP remote

- Server: the `/v1/repos/{repo}/...` endpoints. `chunks/missing` takes a batch of hashes.
  Ref updates are compare-and-swap (`expected_old`, `new`) and enforce locks, roles and branch
  protection.
- Client: `HttpRemoteBackend` with the existing backend shape plus an optional `missing(keys)`
  batch call that push uses when available.

## 5. Milestones

Each one leaves `main` working, tests green and the static demo intact.

### M1 — Foundation
- Split `app.py` into routers; add `ServerSettings`, the repo registry and `/api/repos/{repo}/...`.
- Local project registry, `/api/projects`, open-by-path (local mode only).
- `ApiClient` interface with HTTP and static-bundle implementations.
- Registry and router; existing Diff, DAG, Branches and Audit views re-registered as tab types
  with no behaviour change.
- Confirm the docking library.
- **Done when:** the UI looks and behaves as today, under the new routes, with a project
  switcher that can open a second repo; `export-demo` output still loads.

### M2 — Replay
- `ReplayViewer` tab type: track map with base and head cars, shared clock, play/pause, scrub,
  0.25×–8× speed, live gap readout.
- `LapCharts` cursor driven by the replay clock (lift hover state into a shared cursor).
- Interpolate between trace points by time so motion is smooth at 240 points.
- **Done when:** replay runs for every circuit in the demo repo, live and in the static demo.

### M3 — Workbench shell (read-only)
- Docked tab strip with split panes; layout and open tabs persisted per project.
- Sidebar panels: Files (tree at selected ref), Branches, Changes (local: working tree;
  server: head vs base).
- `tree` and `file` endpoints.
- Viewers: CodeMirror (read-only), YAML semantic diff, STL 3D, Parquet table/chart, Markdown,
  image, binary fallback.
- **Done when:** any file at any ref opens in a tab, several tabs stay open across reload, and
  every tab has a shareable URL.

### M4 — Accounts
- Server DB, password provider, sessions, tokens, roles, admin CLI.
- Login screen; admin pages for users, repo membership and tokens.
- Auth dependency on every route; shared branch-protection check.
- Ledger `actor_id` set from the authenticated user; usage page and quotas.
- **Done when:** an unauthenticated request gets 401 on every non-health route in server mode, a
  `read` member cannot write, and local mode still needs no login.

### M5 — Runs and sync
- Spike: isolated run workspaces (see 4.6).
- `on_event` in the runner, job manager, per-run WebSocket, DAG tab lighting up as stages run.
- `/v1` sync endpoints and `HttpRemoteBackend`; `talos login`, `talos push/pull/clone https://…`.
- `Dockerfile` and `compose.yaml` for `talos serve`.
- **Done when:** a repo is pushed to a containerised server from the CLI, a run is started from
  the browser and streams stage events while it executes, and two runs on different branches do
  not interfere.

### M6 — Write operations
- CodeMirror editing with dirty-tab state; "Commit" writes to a chosen branch with a
  parent-snapshot check so a stale edit is rejected rather than overwriting.
- Branch create/delete, merge, conflict resolution (side-by-side 3D for binaries, pick ours or
  theirs), lock/unlock, start run — all from the UI.
- **Done when:** the README quick-start flow (branch, change flap AoA, run, compare, merge) can
  be done end to end in the browser against a server.

### M7 — Launch polish
- Update `README.md`, `PLAN.md` §6 and `CONTEXT.md` to match.
- Worker and remote-backend entry points; one example plugin (viewer plus worker) in `examples/`.
- Refresh the static demo with replay as the opening view.

## 6. Testing

- **Python**: extend `tests/integration/test_server_api.py` for the new routes; add suites for
  auth and roles (deny by default), sync (push, pull, CAS ref conflict), jobs (event order,
  concurrent runs) and commits (stale parent rejected).
- **Web**: add Vitest for the registry, router and replay clock/interpolation. Add one Playwright
  smoke test per milestone against the demo repo.
- **CI**: `ci.yml` gains the web test step and a job that builds the container and runs the sync
  round trip.

## 7. Production Readiness Additions (P1–P5 Shipped)

Building on M1–M7 above, the following production capabilities are now implemented:

- **P1 OpenFOAM & 3D Fields:** MPI parallel `simpleFoam`, mesh presets (`coarse`/`medium`/`fine`), half-car symmetry, moving ground, rotating wheels, live residual & `Cl`/`Cd` convergence charts, and 3D `Cp`/`p`/`|U|`/`wss` + wake slice rendering.
- **P2 Native STEP/IGES CAD:** Cached OpenCASCADE tessellation (`cascadio` + `trimesh`), assembly parts tree, quality switcher, binary STL export, and direct STEP CFD studies.
- **P3 Team Collaboration:** Pull Requests, review approvals, 3D-pinned comments, auto-CI merge policies, inline CAD lock management, and Discord/Slack/HMAC webhooks.
- **P4 Distributed Compute:** Pull-based remote compute workers (`talos worker start`) with warm CAS sync, lease expiry recovery, and a Slurm HPC (`sbatch`/`squeue`/`scancel`) executor.
- **P5 Rules, Tracks, GC, SSO & Production Ops:** Custom `talos.yaml` `project.regulations` & keep-out zones, GPS/CSV/GPX track import & interactive Rust lap-sim preview, CAS garbage collection with open PR/run snapshot protection, Generic OIDC + GitHub OAuth2 SSO, rate limiting, security headers, and Caddy TLS Compose deployment (`docs/DEPLOYMENT.md`).

## 8. Out of scope

- VS Code extension, Theia, desktop packaging.
- Runtime-loaded third-party frontend plugins.
- Postgres or multi-node replicated control plane (single control plane + distributed `talos worker` pool is supported).
- In-browser B-Rep CAD authoring/editing.
