---
title: Architecture
description: How TalosCI's Rust core, PyO3 bindings, Python package, server and Workbench fit together, and where new code belongs.
sidebar:
  order: 3
---

This page follows a request through the codebase. The machine-checked subsystem registry lives in `docs/ARCHITECTURE.yaml` with per-subsystem responsibilities, invariants, module specs, safety notes, and derived symbol inventories in `docs/architecture/*.yaml` (validated by `scripts/quality/check.py`). For the storage model itself, read the [repository](/handbook/repository/), [store](/handbook/store/) and [restore](/handbook/restore/) chapters of the handbook.

## Components

| Component | Path | Role |
| --- | --- | --- |
| Architecture registry | `docs/ARCHITECTURE.yaml`, `docs/architecture/*.yaml` | Machine-checked map of every subsystem, dependency graph, key flows, invariants, module responsibilities, unsafe proofs, and derived `*.symbols.yaml` inventories |
| `talos-core` | `crates/talos-core/src/` | VCS engine. `cas/` (chunking, hashes, chunk and object stores, `Layout`), `mesh/` (`mesh-cells-v1`, `ugrid-v1`, previews, mesh diffs), `polymesh/` (OpenFOAM matching and deltas), `objects/` (artifacts, snapshots, derivations), `index/` (modular SQLite schema, refs, reflog, tags, retention, locks, staging, linked-workspace tables), `repo/` (`workspace/` with sparse rules and file modes, `merge/` including graph rebase, `history/` with archaeology and bounded bisect, `storage/`, `sync/`, `config/`, `gc.rs`, `diff.rs`, `linked_trees.rs`, `integrity.rs`, `interchange/` for Git, patches, bundles, signing, submodules, hooks, shallow and filtered fetch, `remote/ssh.rs`), `diff/` (structured YAML/JSON diff and merge), `geom/` (Hausdorff surface deviation), `audit/` (hash-chained ledger), `remote/`, `cuda.rs` |
| `talos-py` | `crates/talos-py/src/` | `talos_ci._native`: `NativeRepo` split across `lib.rs`, `workspace.rs`, `workspace_history.rs`, `history.rs`, `changes.rs`, `recovery.rs`, `storage.rs`, `sync.rs`, `blob_sizes.rs`, `interchange.rs`, and `transport.rs` |
| CLI | `python/talos_ci/cli/` | Typer app `talos` (`application.py`, `main.py`) with deferred loading of command families in `dispatch.py` (`workspace.py`, `workspace_history.py`, `history.py`, `changes.py`, `references.py`, `replay.py`, `remotes.py`, `interchange.py`, `simulation_bisect.py`, `mesh.py`, `audit.py`, `identity.py`, `simulation.py`, `server.py`, `install.py`) |
| Repository API | `python/talos_ci/vcs.py` | `TalosRepository`, composing `References` (`references.py`), `WorkspaceChanges` (`changes.py`), `WorkspaceHistory` (`workspace_history.py`), and `Replay` (`replay.py`) over `NativeRepo` |
| Pipeline | `python/talos_ci/pipeline/` | `schema.py` (`talos.yaml`), `runner.py` (DAG and caching), `gates.py` |
| Worker contracts | `python/talos_ci/workers/` | `WorkerSpec`, `WorkerContext`, entry-point lookup, `docker_runner.py` and `slurm_runner.py`. The stage workers themselves live in plugins |
| Plugin loading | `python/talos_ci/plugins.py`, `server/plugin_routes.py` | Discover installed plugins, combine their hooks, mount their routes and serve their Workbench files |
| Remote worker | `python/talos_ci/worker_agent.py` | `talos worker start` daemon |
| Server | `python/talos_ci/server/` | FastAPI app for `talos ui` and `talos serve`, backed by shared WAL SQLite stores (`sqlite_store.py`) |
| Reports | `python/talos_ci/report/` | Engineering diffs, gate explanations, the generic Markdown review, and dispatch to plugin reports |
| MCP | `python/talos_ci/mcp_server/` | `talos mcp serve` |
| Remotes | `python/talos_ci/remote/` | `file`, `s3`, `http(s)` and OpenSSH-native sync backends, tag sync, transfer pinning, and lazy hydration |
| Workbench | `web/src/` | React app, which calls the server API and loads plugin views at runtime |
| Showcase and installer | `site/`, `site-src/` | Static site assembled by `scripts/quality/assemble.py` and `site/install.sh` |
| Docs | `docs-site/` | This site |

Three independent repositories own the simulation code and maintain their own architecture registries.

| Repository | Contents |
| --- | --- |
| [talosci-lapsim](https://github.com/tanmaysheoran/talosci-lapsim/blob/main/docs/ARCHITECTURE.yaml) | `talos-lapsim` Rust solver and track data, the standalone `talosci-lapsim` package, and `talosci-lapsim-plugin` |
| [talosci-motorsports](https://github.com/tanmaysheoran/talosci-motorsports/blob/main/docs/ARCHITECTURE.yaml) | Wing geometry, NeuralFoil and aero-map workers, rear-wing examples, design reports |
| [talosci-openfoam](https://github.com/tanmaysheoran/talosci-openfoam/blob/main/docs/ARCHITECTURE.yaml) | OpenFOAM workers, CFD studies and convergence views |

The host keeps the OpenFOAM `polyMesh` codec, because it stores files rather than running a solver. It also keeps the parametric wing mesh in `crates/talos-core/src/mesh/`, which benchmarks and tests use as a fixture and `talos_ci.generate_wing_stl` exposes.

## Command dispatch, transfer and verification

The CLI dispatch table resolves command families on lookup. Root help loads the
full table, while completion can resolve only matching commands. Typer 0.29.3
has a shortcut for missing optional built-in scalar parameters; custom dispatch
and other value processing use Typer's normal path.

Transfer reports count the stored bytes that a remote would export. Talos can
look up the lengths of reused objects in groups without reading their payloads
for accounting. Publication still requires verification of the stored content.

For the built-in HTTPS client, `python/talos_ci/remote/hosted.py` selects the
[transfer mode](/reference/configuration/#hosted-https-transfers) per operation.
The default is `auto`. With a compatible server, the client groups checks, reads
and writes through `python/talos_ci/server/transfer_api.py`. Account servers advertise
these capabilities by default. Unsupported ordinary transfers fall back to legacy
before the first transfer request. Branch and tag updates
use the existing conditional requests. The server checks the selected history
under the repository write lock before publication. See the
[request counts and timings](/handbook/transfer-performance/#hosted-https-measurements).

Workspace transitions prepare replacements before journal application, then
compare the actual outgoing bytes and mode with the recorded expectation
before moving the original. On Unix, raw staging can preserve zero blocks as
holes without changing logical size. The same journal governs publication and
recovery. The read-only `fsck` path uses separate operation-local scratch outside
the current and main worktrees; see [scratch sizing](/handbook/interchange/#check-stored-data).

## Checking the architecture map

Start in the repository that owns the change. In `docs/ARCHITECTURE.yaml`, find the relevant flow and follow its subsystem to the hand-written `document` and generated `inventory`. For a change across a plugin boundary, also check the plugin's `host_contract` against the host entry points.

Run these commands from that repository's root. The architecture check works independently in all four checkouts.

```bash
npm ci --prefix web
uv run --no-project --python 3.13 --with-requirements scripts/quality/requirements.txt python scripts/quality/check.py
```

Update the subsystem document alongside the code, including source ownership, tests, invariants and any safety or length exceptions. After reviewing the affected symbols and routes, append `--refresh` to the check command to regenerate the inventories. Run the check again without the flag to verify the result. Each repository runs this verification in CI.

## From the CLI to Rust

Most VCS commands take the same path. For example, `talos add`:

1. The console entry point in `cli/main.py` exposes the shared app. `cli/dispatch.py` maps `add` to `cli/workspace.py`, which registers it on the app from `cli/application.py`. The command parses arguments, opens the repository with `TalosRepository.open()`, and calls `repo.add(paths, ...)`.
2. `vcs.py` calls `NativeRepo.add_json(...)` and decodes the JSON result with `json.loads`.
3. `crates/talos-py/src/workspace.rs` acquires the mutex guard through `NativeRepo::call_json` (releasing the GIL with `py.allow_threads` for heavy operations) and calls `TalosRepo::add` in `talos-core`.
4. `crates/talos-core/src/repo/workspace/staging.rs` and `repo/storage/ingest.rs` hash each file, pick a storage layout through `mesh::encode_file` (or the polyMesh prepass), write chunks and objects, and update the SQLite index.
5. The Rust report is serialized with `serde_json` and returned as a string.

The binding conventions are:

- Methods that return structured data end in `_json` and return a JSON string. Python owns the decoding, so the Rust structs only need `Serialize`.
- Rust errors become Python `RuntimeError` through `to_py_err`. The CLI catches them and prints `error: ...`.
- Long operations run inside `py.allow_threads` so server threads are not blocked.

To expose a new core operation, add a public method on `TalosRepo`, a `#[pymethods]` entry on `NativeRepo`, and a wrapper method on `TalosRepository`. Keep logic in Rust and keep the binding thin.

## Optional extras

The base install has only `typer`, `rich` and `httpx`. Every other dependency belongs to an extra. Two rules keep the base install working:

- Import optional packages inside the function that needs them, never at module top level in code reachable from the base CLI.
- Call `require_extra("<extra>")` from `talos_ci._optional` before using a feature. The CLI's `_require_cli_extra` turns a missing extra into a readable install hint.

The `aero`, `lapsim` and `openfoam` extras install plugin packages rather than host code. `ci` contains none of them.

CI syncs with `--no-dev` and asserts that `talos_lapsim`, `neuralfoil`, `numpy`, `pyarrow` and `fastapi` cannot be imported. `tests/test_optional_components.py` blocks optional modules and checks the base CLI.

## From `talos run` to workers

`talos run` calls `pipeline.runner.run_pipeline`, which runs these steps:

1. Loads and validates `talos.yaml` with the Pydantic models in `schema.py`, then orders stages topologically.
2. Resolves each stage's inputs to artifacts by ingesting them through `TalosRepository`.
3. Computes a derivation key in Rust (`compute_derivation_key`) from the stage name, input identities, parameters and the worker's pinned digest. An installed plugin's `stage_params` hook can add values to the key.
4. On a cache hit, restores the recorded outputs. On a miss, loads the worker through the `talos_ci.workers` entry-point group, calls it with a `WorkerContext`, ingests its outputs and records a derivation. Recording a derivation appends an audit ledger event in Rust.
5. Evaluates gates, then optionally stages outputs and commits a snapshot.

[Pipelines and workers](/development/pipelines-and-workers/) covers each step in detail, and the [pipelines handbook chapter](/handbook/pipelines/) covers the derivation model.

## Server and Workbench

`server/app.py:create_app(ServerSettings)` builds one FastAPI app for three modes:

| Mode | Started by | Behavior |
| --- | --- | --- |
| `local` | `talos ui` | Opens projects by path, uses an implicit admin user, and accepts only local `Host` headers |
| `standalone` | `talos serve --data DIR` | Hosts projects under `DIR/repos/` without accounts |
| `server` | `talos serve --data DIR --accounts` | Adds accounts, admin routes and the `/v1` sync API |

Routes use three prefixes. `/api/...` holds JSON endpoints, `/ws/repos/{repo}/runs/{run_id}` streams live run events, and `/v1/repos/{repo}/...` is the CAS sync protocol used by `talos push`, `pull` and `clone` against a hosted server. If `web/dist` (or `TALOS_WEB_DIST`) contains a build, the app also serves the single-page Workbench.

The Workbench is one consumer of this API. Remote workers, the hosted MCP mode (`--server-repo`) and the CLI's HTTP remote use the same endpoints. When the browser app starts, `connectClient()` in `web/src/core/api.ts` checks `/api/health`. If no server answers, it falls back to a static `demo-data.json` bundle. Details are in [Workbench and API](/development/workbench-and-api/).

## Where new code should live

| Change | Location |
| --- | --- |
| New storage encoding, chunking or restore behavior | `crates/talos-core/src/` (see [Extending storage](/development/extending-storage/)) |
| New repository operation exposed to Python | `talos-core` `repo/`, then `talos-py/src/`, then `vcs.py` / `references.py` / `changes.py` / `workspace_history.py` / `replay.py` |
| New CLI command | Register the command in its family module on the app or group from `cli/application.py`. Add new top-level command or group names to `cli/dispatch.py`. Call `TalosRepository`, never `_native` directly. |
| New `talos.yaml` field or gate behavior | `pipeline/schema.py`, `pipeline/runner.py`, `pipeline/gates.py` |
| New solver, analysis stage or domain report | A plugin package (see [Plugins and MCP](/development/plugins-and-mcp/)) |
| New HTTP endpoint | A router module in `server/`, registered in `create_app`, or a plugin `router` for domain features |
| New UI page or file viewer | `web/src/pages/` with a route, or a viewer in `web/src/plugins/index.ts` |
| New solver view | The plugin's own Workbench bundle |
| New agent capability | `mcp_server/server.py` (see [Plugins and MCP](/development/plugins-and-mcp/)) |
| Remote storage backend | A class registered under `talos_ci.remote_backends` |

## Related

- [Handbook: workspace and history](/handbook/workspace-history/)
- [Handbook: moving and verifying releases](/handbook/interchange/)
- [Handbook overview](/handbook/)
- [Handbook: repository](/handbook/repository/)
- [Handbook: Workbench](/handbook/workbench/)
- [Local setup](/development/local-setup/)
