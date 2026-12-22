---
title: Plugins and MCP
description: Extend TalosCI with installed Python packages that add workers, routes, reports and Workbench views, and add MCP tools without weakening the agent guardrails.
sidebar:
  order: 7
---

TalosCI finds plugins through Python entry points in the packages installed next to it. A plugin can add pipeline workers, server routes, example projects, report formats and prebuilt Workbench views. Installing or removing one needs a server restart, not a Workbench rebuild. The MCP server is a separate surface for engineering agents, with stricter rules than the CLI.

## Extension points

| Extension | Mechanism | Provided by |
| --- | --- | --- |
| Pipeline workers | `talos_ci.workers` entry point naming a `WorkerSpec` | Plugins only. The host ships no workers |
| Domain features | `talos_ci.plugins.v1` entry point naming a manifest | `lapsim`, `motorsport`, `openfoam` |
| Remote storage backends | `talos_ci.remote_backends` entry point, keyed by URL scheme | Host: `file`, `s3`, `http`, `https` |
| Server auth providers | `talos_ci.auth_providers` entry point, selected by `ServerSettings.auth_provider` | Host: `password` |
| Workbench file viewers | `registry.registerViewer(...)` in `web/src/plugins/index.ts`, compiled into the build | Host: Markdown, YAML diff, STL, Parquet and others |

## First-party plugins

Each plugin lives in its own repository and versions separately from the host.

| Repository | Package | Extra | Adds |
| --- | --- | --- | --- |
| [talosci-motorsports](https://github.com/tanmaysheoran/talosci-motorsports) | `talosci-motorsport` | `aero` | Wing geometry, NeuralFoil and aero-map workers, rulebook limits, rear-wing examples, design reports |
| [talosci-lapsim](https://github.com/tanmaysheoran/talosci-lapsim) | `talosci-lapsim-plugin` | `lapsim` | Lap-time worker, track import, lap replay. Uses the standalone `talosci-lapsim` solver |
| [talosci-openfoam](https://github.com/tanmaysheoran/talosci-openfoam) | `talosci-openfoam` | `openfoam` | OpenFOAM workers, CFD studies, case summary, convergence charts |

They keep the worker names, digests and API routes that earlier TalosCI versions shipped, so existing `talos.yaml` files and cached derivations still match. Old import paths such as `talos_ci.workers.geometry` resolve to the plugin's module when it is installed. Without it, they name the component to add.

[Local setup](/development/local-setup/#build-the-plugins) explains how to build these packages from checkouts.

## Write a plugin

Declare the manifest in your package's `pyproject.toml`. The entry-point name is the plugin id. It starts with a lowercase letter or digit and can contain `_` and `-`, up to 64 characters.

```toml
[project]
name = "my-team-plugin"
version = "1.0.0"
dependencies = ["talosci[ci]>=0.3,<0.4"]

[project.entry-points."talos_ci.plugins.v1"]
my_team = "my_team_plugin:PLUGIN"
```

The manifest is a plain dictionary. Talos loads it whenever it lists plugins, so keep the package's `__init__.py` cheap and refer to code as `"module:attribute"` strings. Talos imports those only when it needs them.

```python
from pathlib import Path

ROOT = Path(__file__).resolve().parent

PLUGIN = {
    "templates": {"drone-frame": ROOT / "examples" / "drone-frame"},
    "enrich_diff": "my_team_plugin.review:enrich_diff",
    "reports": {"mass_brief": "my_team_plugin.review:mass_brief"},
}
```

```python
def enrich_diff(repo, base_ref, head_ref, *, include_traces, max_trace_points):
    return {"frame_mass_g": {"base": 412.0, "head": 398.5}}


def mass_brief(repo, base_ref, head_ref, *, format):
    return f"# Mass brief: {base_ref} to {head_ref}\n"
```

After installing the package, `talos init ./frame --example drone-frame` and `talos report main HEAD --format mass_brief` use it.

### Manifest keys

Every key is optional.

| Key | Value | Effect |
| --- | --- | --- |
| `router` | Reference to a FastAPI `APIRouter` | Adds HTTP routes under `/api/repos/{repo}/` |
| `templates` | Map of name to absolute directory | Adds projects to `talos init --example` and the New project page |
| `web` | Absolute path to a directory with `index.js` and optionally `style.css` | Adds Workbench views |
| `enrich_diff` | Reference to `(repo, base_ref, head_ref, *, include_traces, max_trace_points) -> dict` | Adds fields to the engineering diff |
| `reports` | Map of report id to a reference to `(repo, base_ref, head_ref, *, format) -> str` | Adds `talos report --format` choices. An entry named `markdown` replaces the generic review |
| `stage_params` | Reference to `(worker_name, project, params) -> (key_params, worker_params)` | Adds values to a stage's cache key and to the parameters its worker receives |
| `legality_margins` | Reference to a function that checks a bounding box against a rulebook | Adds rulebook limits to model analysis. Only one plugin may provide it |

`talos report --html` uses the report id `fsae_design_html`, which takes only the repository and the two revisions.

Build paths for `templates` and `web` from your installed module's `Path(__file__).resolve().parent`. Talos rejects relative paths so running a command from another directory cannot change which files the plugin supplies. Operators can override templates by slug with `TALOS_EXAMPLES_DIR`.

Talos raises `PluginError` when a manifest is invalid, or when two plugins claim the same id, route, template, report, diff field or stage parameter. A plugin cannot replace the host's own routes or diff fields. The server checks routes and assets at startup and does not start if they conflict.

### Server routes

Give the router the prefix `/api/repos/{repo}`. The host rejects any other path, and WebSocket routes. Plugin requests pass the same authentication, write-header and rate-limit checks as host requests, and the host checks that the caller can open the project. For anything that writes, also call `require_repo_role(request, user, repo, "write")` and `protect_branch`, as [host endpoints do](/development/workbench-and-api/#adding-an-endpoint).

### Workbench views

`index.js` is an ES module whose default export is an object of React components. Build it in your package and ship it in the wheel. The Workbench sets `globalThis.TalosWorkbench` before loading it, with:

- `React`, `useRepo`, `useSession`, `useResource`, `useNavigate`, `runPath`
- `Dialog`, `ResizeHandle`, `Icon`, `DeltaBar`, `humanizeCircuit`, `humanizeIdentifier`

Use that React instance. Bundling a second copy breaks hooks. The first-party plugins alias `react` to a small module that reads the global.

The Workbench renders named exports in fixed places:

| Plugin id | Exports |
| --- | --- |
| `lapsim` | `ReplayViewer`, `TrackVehiclePreview`, `CircuitsBand` |
| `openfoam` | `CfdStudyDialog`, `CaseSummaryCard`, `RunResults`, `ConvergenceCharts`, `extractTelemetrySeries` |
| `motorsport` | `AeroMetrics` |

The run page passes `run`, `stages`, `events`, `live` and a `renderField` callback to `RunResults`. The plugin uses the session client to fetch saved residuals and surface fields. Without the plugin, users can still read the log and download individual outputs.

Bundles from other plugins are loaded, but the Workbench has nowhere to show them yet. A new place needs a host change, starting with `WorkbenchPlugins` in `web/src/app/PluginsContext.tsx`.

If a bundle fails to load, the Workbench logs the error to the browser console and carries on. If a view fails while rendering, an error replaces that view only.

### Trust

:::danger[Plugins run with full access]
Plugin Python runs with the permissions of the CLI or server, and its JavaScript runs in every signed-in user's browser. Install only packages you trust.
:::

- Talos loads plugins only from its own Python environment. It never loads plugin code from a repository, an upload or `talos.yaml`, and a project cannot install one.
- `GET /api/plugins` lists installed views. `/api/plugins/{id}/index.js` and `/api/plugins/{id}/style.css` are the only files served from a plugin package. The browser refuses any other location.

## The example worker and viewer

`examples/workbench-plugin/` shows the two smaller extension points: a worker, and a file viewer compiled into the Workbench.

**Worker.** `mesh_notes.py` defines `SPEC = WorkerSpec("mesh_notes:run", "example-mesh-notes:v1")` and a `run(context)` function that writes a Markdown file and returns a `WorkerResult`. Its `pyproject.toml` registers the spec:

```toml
[project.entry-points."talos_ci.workers"]
"example.mesh_notes" = "mesh_notes:SPEC"
```

Install it into the Talos environment and add a stage to the rear-wing example, which needs the `motorsport` extra:

```bash
uv pip install -e examples/workbench-plugin
```

```yaml
mesh_notes:
  worker: example.mesh_notes
  inputs:
    mesh: geometry.mesh
  outputs:
    notes: build/rear-wing.mesh-notes.md
```

Talos reads `SPEC.digest` for the cache key and imports `run` only when the stage has no cached derivation.

**Viewer.** `MeshNotesViewer.tsx` exports `registerMeshNotes(registry)`, which registers a viewer that matches paths ending in `.mesh-notes.md`. To use it, copy the file into `web/src/plugins/`, import and call `registerMeshNotes(registry)` in `web/src/plugins/index.ts`, and rebuild `web/`.

For a real worker, follow the checklist in [Pipelines and workers](/development/pipelines-and-workers/#adding-a-worker).

## MCP server architecture

`talos mcp serve` (`mcp` extra) calls `create_mcp_server` in `python/talos_ci/mcp_server/server.py`. That function builds an `MCPServer` from the `mcp` SDK with nine tools, three resources, one resource template and up to three prompts. Each tool delegates to a service object:

- **`TalosMcpService`** works on a local repository (`--repo`, or the current directory).
- **`HostedMcpService`** (`mcp_server/hosted.py`) is used with `--server-repo URL`. It calls the hosted `/api/repos/...` endpoints with the token saved by `talos login` and follows runs over WebSocket. It runs only over stdio and does not support sweeps.

| Kind | Names |
| --- | --- |
| Tools | `talos_repo_status`, `talos_list_snapshots`, `talos_diff_snapshots`, `talos_trace_lineage`, `talos_explain_gate_failure`, `talos_query_audit_ledger`, `talos_run_pipeline`, `talos_propose_sweep`, `talos_generate_report` |
| Resources | `talos://repo/status`, `talos://dag/current`, `talos://audit/budget`, template `talos://snapshots/{snapshot_id}/summary` |
| Prompts | `diagnose_lap_regression` (`lapsim` plugin), `review_aero_branch` and `prepare_fsae_design_defense` (`motorsport` plugin) |

A local server offers a prompt only when its plugin is installed. With `--server-repo`, all three are listed. `talos_generate_report` accepts `markdown` and any report format an installed plugin adds.

### Transports

- `--transport stdio` is the default and is the mode used by desktop and IDE agents.
- `--transport http` (or `streamable-http`) serves streamable HTTP at `http://<host>:<port>/mcp`. The defaults are `127.0.0.1` and port `8765`.

`--server-repo` cannot be combined with `--repo` or with the HTTP transport.

## Guardrails

Agent-facing code must keep these properties:

- **Protected branches.** `protection.DEFAULT_PROTECTED_BRANCHES` is `{"main", "master"}`. `check_branch_update(..., actor_type="agent")` refuses any agent commit to them. `talos_propose_sweep` also refuses a `branch_prefix` that matches a protected branch, and never reuses a protected or existing branch name.
- **Budgets.** Runs are capped at `budgets.agent_max_atr_units` from `talos.yaml`. The local service rejects a requested `max_atr_units` above that cap. In hosted mode, the server uses the smaller of the two values. Sweeps share one budget and stop when it runs out.
- **Isolation.** Pipeline runs and sweeps execute in scratch workspaces (`server/workspaces.workspace`). Derivations and snapshots are published back under `repo_lock`, so an agent never edits the user's working tree.
- **Attribution.** Agent runs record `actor_type="agent"`, so the audit ledger and budget reports separate agent compute from human and CI compute.
- **Bounded reads.** List-style tools clamp their limits, for example 1 to 200 snapshots or 1 to 500 audit rows.

## Adding a tool

1. **Implement the logic on the service.** Add a method to `TalosMcpService`. Reuse `report/analysis.py`, `TalosRepository` or the pipeline runner instead of duplicating logic. Return JSON-serializable values.
2. **Decide on hosted support.** Add a matching method to `HostedMcpService` that calls an existing API endpoint. If the hosted path cannot support the tool, raise a clear `ValueError`, as `propose_sweep` does.
3. **Register the tool** inside `create_mcp_server` with `@mcp.tool(name="talos_<verb>_<noun>", description=...)`. The description is what the model reads, so state inputs, outputs and limits precisely.
4. **Default to read-only.** For a tool that writes, call `check_branch_update` with `actor_type="agent"`, enforce the agent budget, and run inside a workspace. Validate branch names and paths (`_SAFE_BRANCH_RE`, `safe_path`).
5. **Clamp inputs.** Bound counts and sizes, and reject non-positive budgets.
6. **Update the counts.** The module docstring, the `create_mcp_server` docstring and the user docs state the number of tools.

## Testing MCP changes

`tests/integration/test_mcp_server.py` runs a small pipeline and then uses the server directly. It awaits `server.list_tools()`, `list_resources()`, `list_resource_templates()`, `list_prompts()` and `read_resource(...)`. Add the new tool name to the expected set and test its guardrails the way `test_mcp_guardrails_block_protected_branch_and_budget_overrun` does:

```bash
uv run --no-sync pytest tests/integration/test_mcp_server.py -v
```

To try a change by hand, point an MCP client at the checkout's CLI:

```json
{
  "mcpServers": {
    "talos": {
      "command": "/path/to/talosci/.venv/bin/talos",
      "args": ["mcp", "serve", "--transport", "stdio", "--repo", "/path/to/scratch-repo"]
    }
  }
}
```

:::caution
Test agents against a scratch repository, such as one created with `talos init ./scratch`. With the OpenFOAM plugin installed, a `cfd` profile can start real Docker or Slurm jobs.
:::

## Related

- [Pipelines and workers](/development/pipelines-and-workers/)
- [Workbench and API](/development/workbench-and-api/)
- [Handbook: audit](/handbook/audit/)
- [CLI reference](/reference/cli/)
