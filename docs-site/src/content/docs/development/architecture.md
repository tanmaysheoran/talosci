---
title: Architecture
description: How TalosCI's Rust core, PyO3 bindings, Python package, server and Workbench fit together, and where new code belongs.
sidebar:
  order: 3
---

This page follows a request through the codebase. For the storage model itself, read the [repository](/handbook/repository/), [store](/handbook/store/) and [restore](/handbook/restore/) chapters of the handbook.

## Components

| Component | Path | Role |
| --- | --- | --- |
| `talos-core` | `crates/talos-core/src/` | VCS engine. `cas/` (chunking, hashes, chunk and object stores, `Layout`), `mesh/` (`mesh-cells-v1`, `ugrid-v1`, previews, mesh diffs), `polymesh/` (OpenFOAM matching and deltas), `objects/` (artifacts, snapshots, derivations), `index/` (SQLite), `repo/` (repository operations, config, ignore rules), `diff/` (structured YAML/JSON diff and merge), `geom/` (Hausdorff surface deviation), `audit/` (hash-chained ledger), `remote/`, `cuda.rs` |
| `talos-py` | `crates/talos-py/src/lib.rs` | `talos_ci._native`: module functions plus the `NativeRepo` class |
| `talos-lapsim` | `crates/talos-lapsim/src/` | Lap-time solver, track and vehicle models |
| `talos-lapsim-py` | `crates/talos-lapsim-py/` | `talosci-lapsim` package, `talos_lapsim` module, `talos-lapsim` command |
| CLI | `python/talos_ci/cli/main.py` | Typer app `talos`, with sub-apps `mesh`, `mcp`, `audit`, `remote`, `server`, `worker` |
| Repository API | `python/talos_ci/vcs.py` | `TalosRepository`, a typed wrapper over `NativeRepo` |
| Pipeline | `python/talos_ci/pipeline/` | `schema.py` (`talos.yaml`), `runner.py` (DAG and caching), `gates.py` |
| Workers | `python/talos_ci/workers/` | Stage workers plus `docker_runner.py` and `slurm_runner.py` |
| Remote worker | `python/talos_ci/worker_agent.py` | `talos worker start` daemon |
| Server | `python/talos_ci/server/` | FastAPI app for `talos ui` and `talos serve` |
| Reports | `python/talos_ci/report/` | Enriched diffs, gate explanations, Markdown and HTML packs |
| MCP | `python/talos_ci/mcp_server/` | `talos mcp serve` |
| Remotes | `python/talos_ci/remote/` | `file`, `s3`, `http(s)` sync backends |
| Workbench | `web/src/` | React app, which calls the server API |
| Showcase and installer | `site/` | Static site and `install.sh` |
| Docs | `docs-site/` | This site |

## From the CLI to Rust

Most VCS commands take the same path. For example, `talos add`:

1. `cli/main.py` parses arguments, opens the repository with `TalosRepository.open()`, and calls `repo.add(paths, ...)`.
2. `vcs.py` calls `NativeRepo.add_json(...)` and decodes the JSON result with `json.loads`.
3. `crates/talos-py/src/lib.rs` releases the GIL with `py.allow_threads`, locks the repository mutex, and calls `TalosRepo::add` in `talos-core`.
4. `repo/mod.rs` hashes each file, picks a storage layout through `mesh::encode_file` (or the polyMesh prepass), writes chunks and objects, and updates the SQLite index.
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

CI syncs with `--no-dev` and asserts that `talos_lapsim`, `neuralfoil`, `numpy`, `pyarrow` and `fastapi` cannot be imported. `tests/test_optional_components.py` blocks optional modules and checks the base CLI.

## From `talos run` to workers

`talos run` calls `pipeline.runner.run_pipeline`, which runs these steps:

1. Loads and validates `talos.yaml` with the Pydantic models in `schema.py`, then orders stages topologically.
2. Resolves each stage's inputs to artifacts by ingesting them through `TalosRepository`.
3. Computes a derivation key in Rust (`compute_derivation_key`) from the stage name, input identities, parameters and the worker's pinned digest.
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
| New repository operation exposed to Python | `talos-core` `repo/`, then `talos-py`, then `vcs.py` |
| New CLI command | `cli/main.py`, calling `TalosRepository` or a Python module, never `_native` directly |
| New `talos.yaml` field or gate behavior | `pipeline/schema.py`, `pipeline/runner.py`, `pipeline/gates.py` |
| New solver or analysis stage | A worker module plus a `talos_ci.workers` entry point, or a separate package |
| New HTTP endpoint | A router module in `server/`, registered in `create_app` |
| New UI page or file viewer | `web/src/pages/` with a route, or a viewer in `web/src/plugins/index.ts` |
| New agent capability | `mcp_server/server.py` (see [Plugins and MCP](/development/plugins-and-mcp/)) |
| Remote storage backend | A class registered under `talos_ci.remote_backends` |

## Related

- [Handbook overview](/handbook/)
- [Handbook: repository](/handbook/repository/)
- [Handbook: Workbench](/handbook/workbench/)
- [Local setup](/development/local-setup/)
