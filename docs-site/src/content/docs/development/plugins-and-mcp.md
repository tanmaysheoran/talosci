---
title: Plugins and MCP
description: Extend TalosCI through entry points and compiled-in viewers, and add or test MCP tools without weakening the agent guardrails.
sidebar:
  order: 7
---

TalosCI has two kinds of extension point. Python packages register entry points that Talos discovers at runtime. Workbench viewers are compiled into the web build. The MCP server is a separate surface for engineering agents, with stricter rules than the CLI.

## Extension points

| Extension | Mechanism | Built-in examples |
| --- | --- | --- |
| Pipeline workers | `talos_ci.workers` entry point pointing at a `WorkerSpec` | `talos.workers.geometry`, `neuralfoil_vlm`, `openfoam_simplefoam`, `talos.workers.lapsim_rust` |
| Remote storage backends | `talos_ci.remote_backends` entry point, keyed by URL scheme | `file`, `s3`, `http`, `https` |
| Server auth providers | `talos_ci.auth_providers` entry point, selected by `ServerSettings.auth_provider` | `password` |
| Workbench file viewers | `registry.registerViewer(...)` in `web/src/plugins/index.ts`, compiled into the build | Markdown, YAML diff, STL, Parquet |

The built-in entries are declared in the root `pyproject.toml`. The Workbench does not load frontend plugins at runtime. A new viewer means a source change and a rebuild of `web/`.

## The example plugin

`examples/workbench-plugin/` adds a worker and a matching viewer.

**Worker.** `mesh_notes.py` defines `SPEC = WorkerSpec("mesh_notes:run", "example-mesh-notes:v1")` and a `run(context)` function that writes a Markdown file and returns a `WorkerResult`. Its `pyproject.toml` registers the spec:

```toml
[project.entry-points."talos_ci.workers"]
"example.mesh_notes" = "mesh_notes:SPEC"
```

Install it into the Talos environment and reference it from a stage:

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

For a real plugin, follow the worker checklist in [Pipelines and workers](/development/pipelines-and-workers/#adding-a-worker). Choose a namespaced entry-point name, pin a digest you will bump when behavior changes, and set `extra` and `hosted` correctly.

## MCP server architecture

`talos mcp serve` (`mcp` extra) calls `create_mcp_server` in `python/talos_ci/mcp_server/server.py`. That function builds an `MCPServer` from the `mcp` SDK with nine tools, three resources, one resource template and three prompts. Each tool delegates to a service object:

- **`TalosMcpService`** works on a local repository (`--repo`, or the current directory).
- **`HostedMcpService`** (`mcp_server/hosted.py`) is used with `--server-repo URL`. It calls the hosted `/api/repos/...` endpoints with the token saved by `talos login` and follows runs over WebSocket. It runs only over stdio and does not support sweeps.

| Kind | Names |
| --- | --- |
| Tools | `talos_repo_status`, `talos_list_snapshots`, `talos_diff_snapshots`, `talos_trace_lineage`, `talos_explain_gate_failure`, `talos_query_audit_ledger`, `talos_run_pipeline`, `talos_propose_sweep`, `talos_generate_report` |
| Resources | `talos://repo/status`, `talos://dag/current`, `talos://audit/budget`, template `talos://snapshots/{snapshot_id}/summary` |
| Prompts | `diagnose_lap_regression`, `review_aero_branch`, `prepare_fsae_design_defense` |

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

`tests/integration/test_mcp_server.py` seeds a repository from `assets/examples/fsae-rear-wing`, runs the fast profile, and then uses the server directly. It awaits `server.list_tools()`, `list_resources()`, `list_resource_templates()`, `list_prompts()` and `read_resource(...)`. Add the new tool name to the expected set and test its guardrails the way `test_mcp_guardrails_block_protected_branch_and_budget_overrun` does:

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
Test agents against a scratch repository, such as one created with `talos init ./scratch --example fsae-rear-wing`. A `cfd` profile can start real Docker or Slurm jobs.
:::

## Related

- [Pipelines and workers](/development/pipelines-and-workers/)
- [Workbench and API](/development/workbench-and-api/)
- [Handbook: audit](/handbook/audit/)
- [CLI reference](/reference/cli/)
