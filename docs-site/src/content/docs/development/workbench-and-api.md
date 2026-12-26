---
title: Workbench and API
description: Work on the FastAPI server and the React Workbench, covering server modes, routers, auth and roles, live run events, builds and tests.
sidebar:
  order: 6
---

The server in `python/talos_ci/server/` provides the HTTP and WebSocket API. The React app in `web/` is one client of that API. Remote workers, the hosted MCP mode and the CLI's HTTP remote use the same endpoints, so design an endpoint for every caller, not only for the browser. For the user-facing tour, see the [Workbench handbook chapter](/handbook/workbench/).

## Server layout

| Module | Responsibility |
| --- | --- |
| `app.py` | `create_app(ServerSettings)`: state, auth middleware, rate limiting, router registration, single-page app hosting |
| `settings.py` | Frozen `ServerSettings` dataclass, including OIDC and GitHub settings read from `TALOS_*` variables |
| `auth.py`, `accounts.py`, `sso.py`, `admin.py` | Sessions, personal tokens, repository roles, OIDC and GitHub login, admin users and quotas |
| `projects.py`, `project_registry.py`, `project_files.py`, `project_mounts.py`, `repos.py`, `files.py`, `writes.py`, `uploads.py` | Project registry, read endpoints, commits, branches, locks, uploads |
| `runs.py`, `run_store.py` | `JobManager`, persistent run history and events, WebSocket streaming |
| `workers_api.py` | Remote worker pool and leases |
| `pulls.py`, `collab_store.py`, `webhooks.py` | Pull requests, reviews, comments, webhook delivery |
| `models.py` | CAD model analysis, unit conversion and STEP export |
| `plugin_routes.py` | Mounts routers from installed plugins and serves `/api/plugins` and their Workbench files |
| `sync.py` | `/v1/repos/{repo}` CAS sync protocol (accounts mode only) |
| `transfer_api.py`, `transfer_limits.py`, `transfer_store.py` | Default [batch requests](/reference/configuration/#hosted-https-transfers) under `/v1/repos/{repo}/transfer/`, request limits and verified storage in accounts mode |
| `workspaces.py` | Scratch workspaces, repository locks, branch protection helpers |
| `security.py` | Sliding-window rate limiter and security headers |

Domain endpoints come from [plugins](/development/plugins-and-mcp/) and exist only while the plugin is installed. Their paths under `/api/repos/{repo}` are:

| Plugin | Endpoints |
| --- | --- |
| `lapsim` | `POST /lapsim/preview`, `POST /tracks/import` |
| `openfoam` | `POST /studies`, `GET /models/case-summary` |

Rulebook limits in model analysis and the `fsae_design` report come from the `motorsport` plugin. Without it, model analysis returns no legality result, and requesting that report returns 503 with an install hint.

## Modes

`ServerSettings.mode` depends on two settings:

- With no `data_dir` (`talos ui`), the mode is `local`. Projects open by path, the implicit user `local` is an admin, and requests must use a local `Host` header.
- With a `data_dir` but no accounts (`talos serve --data DIR`), the mode is `standalone`. Projects live under `DIR/repos/`.
- With a `data_dir` and accounts (`talos serve --data DIR --accounts`), the mode is `server`. The app loads an auth provider from the `talos_ci.auth_providers` entry-point group (`password` by default, backed by `DIR/server.sqlite`) and adds the account, admin and sync routers.

Check `settings.mode != "local"` when behavior must differ for hosted projects. For example, hosted writes run in scratch workspaces rather than the user's working tree.

### Local project removal

`DELETE /api/projects/{project_id}` accepts a JSON body over a loopback connection in local mode. Send `{"action":"remove"}` to forget a registration, including a missing folder. Permanent deletion requires `action: "delete"`, the exact project name in `confirm_name` and the `delete_token` from the current `GET /api/projects?summary=1` record. The server resolves the folder from the registry. A changed folder returns `409`; active work can return `423`. Refresh the project list after either action. Permanent deletion requires Linux or macOS.

## Request handling

Every `/api` and `/v1` request except `/api/health` passes through the `authorize` middleware in `app.py`:

- **Authentication.** `auth.authenticate` accepts a session cookie (`talos_session`) or `Authorization: Bearer <token>`. Personal access tokens start with `talos_`. Workers may instead send `X-Talos-Worker-Secret` on `/api/workers` routes.
- **Write protection.** Non-GET requests must send `X-Talos-Request: 1` unless they authenticate with a bearer token in accounts mode. If an `Origin` header is present, it must match `Host`.
- **Author time zone.** Requests that commit, upload or merge can send `X-Talos-UTC-Offset` with the author's offset in minutes east of UTC, such as `330` or `-480`. It becomes a permanent part of the snapshot. Without it, the snapshot is stored in UTC. Values beyond 840 minutes either way return 400. See [what the offset reveals](/reference/configuration/#record-your-utc-offset).
- **Rate limits.** Per IP, login and `/api/auth/` requests are limited to 30 per minute. `POST` requests to `.../uploads` and `.../studies` are limited to 120 per minute.
- **Headers.** API responses get `Cache-Control: no-store`. All responses get `nosniff`, `X-Frame-Options: DENY`, `Referrer-Policy: same-origin`, and HSTS over HTTPS.

### Rename, move or copy files

`POST /api/repos/{repo}/commits` accepts a `source` path in a change. The server copies that file from the parent snapshot, so the client never downloads or uploads its contents. To rename a file, add the deletion of the old path in the same commit:

```json
{
  "branch": "main",
  "parent": "<branch tip>",
  "message": "Rename cad/a.stl to cad/b.stl",
  "changes": [
    { "path": "cad/b.stl", "text": null, "source": "cad/a.stl" },
    { "path": "cad/a.stl", "text": null }
  ]
}
```

An existing destination or a moved branch returns `409`, and a path locked by someone else returns `423`. `GET /api/repos/{repo}/tree?sizes=true` adds `size_bytes` to each entry. `GET /api/repos/{repo}/merges` lists the branches that have a pending merge.

### Adding an endpoint

1. Add the handler to the router that owns the resource. Repository routes use `APIRouter(prefix="/api/repos/{repo}")`. For a new area, create a module and register its router in `create_app`. Put solver-specific endpoints in a plugin's `router` instead.
2. Take `user: CurrentUser` and call `require_repo_role(request, user, repo, "read" | "write" | "admin")`. Roles are ordered by `ROLE_LEVELS`. Outside accounts mode every user is `admin`.
3. Route branch updates through `protection.check_branch_update` or `workspaces.protect_branch`. Only project admins can update `main` or `master`, and agents never can.
4. For hosted writes, use `workspaces.workspace(...)` and hold `repo_lock(repo)` while publishing results back to the shared store.
5. Run heavy work in a thread or the job manager, never in the event loop.
6. Add the method to the `ApiClient` interface in `web/src/core/api.ts` and implement it in `HttpApiClient` (and `StaticBundleClient` if tests still exercise it).

## Auth, roles and SSO

Password accounts, sessions, tokens, repository membership and quotas are stored in `server.sqlite` through `accounts.py`. `sso.py` adds generic OIDC (discovery, PKCE, JWKS verification, domain allowlist) and GitHub OAuth2 (organization allowlist). It is configured with the `TALOS_OIDC_*` and `TALOS_GITHUB_*` variables in `ServerSettings`, and OIDC token checks need the `sso` extra. `docs/DEPLOYMENT.md` lists the callback URLs. Webhook targets go through `webhooks.validate_webhook_url` before delivery.

## Runs and live events

`POST /api/repos/{repo}/runs` creates a job in `runs.JobManager`. Events (`queued`, stage events, `log`, `output`, `telemetry`, `gate_result`, `done`, `error`) are stored by `RunStore`, which persists history, events and capped log files in SQLite per repository. The job manager then notifies subscribers.

Clients follow a run over `/ws/repos/{repo}/runs/{run_id}`. The socket rejects other origins (close code 4403) and unauthenticated users (4401), and requires `read` access. The `after` query parameter resumes from a sequence number, and the browser removes duplicate events with `createEventDeduper`. Solver telemetry such as residuals and force coefficients is throttled to about two updates per second before it is stored.

## The React app

The Workbench uses Vite, React 19, `react-router` 8, three.js and CodeMirror.

| Path | Contents |
| --- | --- |
| `src/main.tsx` | Bootstraps the HTTP client and browser router |
| `src/core/api.ts` | `ApiClient` interface, `HttpApiClient`, `StaticBundleClient`, `connectClient()` |
| `src/core/registry.ts` | Viewer registry and `canWrite` |
| `src/core/plugins.ts` | Reads `/api/plugins`, checks each asset URL and imports the bundles |
| `src/app/PluginsContext.tsx` | `usePlugins()` and `usePlugin(id)`, with the component types each plugin exports |
| `src/app/workbenchHost.ts` | `globalThis.TalosWorkbench`, the React instance, hooks and widgets shared with plugins |
| `src/app/routes.tsx` | Route table (`/:repo/tree`, `blob`, `commits`, `compare`, `pulls`, `actions`, `branches`, `audit`, `settings`) |
| `src/pages/` | One component per route |
| `src/shell/` | Layouts, login, empty states |
| `src/core/actions/` | One menu builder for each kind of object |
| `src/components/` | CAD viewports, diff tables, menus, dialogs, `PluginBoundary` |
| `src/viewers/` | File and review viewers |
| `src/plugins/index.ts` | Registers the built-in file viewers |

Where to add UI features:

- A **page** goes in `src/pages/` with an entry in `routes.tsx`.
- A **file viewer** is registered in `src/plugins/index.ts` with `registerViewer({ id, title, match, component })`. A viewer receives `{ client, repo, resource, theme }` and touches no global state.
- A **solver-specific view**, such as lap replay or CFD charts, belongs in that plugin's bundle. Render it with `usePlugin(id)` inside a `PluginBoundary`, and handle the plugin being absent.
- An **action** on a file, branch, run or similar object goes in its builder in `src/core/actions/`. The row menu, the **⋯** button and the page menu all use that builder. Return items in the order open, copy, compare, change, delete. Leave out what the user may never do, and disable what is unavailable now with a reason.
- A **list** uses `useListSelection`, `useSort`, `SortHeader` and `useMenu`. `web/e2e/foundationHarness.tsx` is a complete example.
- **Shared widgets** go in `src/components/`. Adding one to `workbenchHost.ts` makes it part of the plugin API, so keep it compatible.
- **Server data** should come through `useApiClient()` from `ApiContext` rather than `fetch` in a component, so the feature works cleanly with mocked clients in tests.

`connectClient()` checks `/api/health` and throws `"Could not connect to TalosCI."` if no server answers. There is no built-in static demo project fallback, and the New Project form defaults its template selector to `"Empty project"`.

## Build and serve

```bash
npm --prefix web ci
npm --prefix web run build
```

`build` runs `tsc` and then `vite build` into `web/dist`. The server serves `web/dist` from the checkout, or the directory in `TALOS_WEB_DIST`. The Docker image builds the web app in a Node 22 stage and sets `TALOS_WEB_DIST=/opt/talos/web`.

Plugin views are not part of this build. They ship prebuilt in each plugin package, so after installing or removing a plugin you only restart the server.

## Tests

- **Python API tests** build the app with `create_app(ServerSettings(...))` and use FastAPI's `TestClient`. Examples include `tests/integration/test_server_api.py`, `test_plugin_server.py`, `test_workbench_hosted.py`, `test_pulls_and_webhooks.py`, `test_run_history.py` and `test_remote_worker.py`.
- **Unit tests** are Vitest files (`*.test.ts`) next to the code under `web/src`. Run them with `npm --prefix web test`.
- **Browser tests** live in `web/e2e/`. Every spec except the last two below runs against `vite preview` on port 4173 with mocked `/api/*` responses. `hosted.spec.ts` needs `TALOS_E2E_URL` (and optionally `TALOS_E2E_PASSWORD`) pointing at a running accounts-mode server. `standalone.spec.ts` needs `TALOS_STANDALONE_E2E_URL`.

```bash
cd web
npx playwright install --with-deps chromium
npm run test:e2e
```

The `workbench-server` CI job shows the full hosted flow without plugins: it builds the container, creates an admin user, pushes and clones a repository, and then runs the hosted and standalone specs. The `workbench` job in `plugins.yml` repeats it with all three plugins.

## Related

- [Handbook: Workbench](/handbook/workbench/)
- [Architecture](/development/architecture/#server-and-workbench)
- [Plugins and MCP](/development/plugins-and-mcp/)
- [Configuration reference](/reference/configuration/)
