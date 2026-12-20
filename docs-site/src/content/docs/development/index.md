---
title: Developer guides
description: Where to start when you change TalosCI itself, with a map of the layers and the codebase.
sidebar:
  order: 1
---

These guides are for people who change TalosCI itself: the Rust storage engine, the Python CLI and server, the pipeline workers, the Workbench, or the installer. To use TalosCI on engineering models, go to [Start here](/start/). For detailed explanations of storage and codec internals, see the [engineering handbook](/handbook/repository/).

## How the layers fit together

TalosCI is one repository with several layers. Each layer depends only on the ones below it.

```text
 Clients     talos CLI · Workbench (web/) · MCP agents · remote workers · CI PR gate
               │              │                  │              │
 Python      talos_ci: cli · pipeline · workers · server · mcp_server · report · remote
               │
 Bindings    talos-py  →  talos_ci._native  (PyO3, JSON across the boundary)
               │
 Rust core   talos-core: CAS · layouts/codecs · objects · SQLite index · diff · audit · remote
```

- **`talos-core`** implements the version control system: content-addressed chunks, storage layouts (`raw-cdc`, `mesh-cells-v1`, `ugrid-v1`, `polymesh-delta-v1`), the object model, the SQLite index, structured and geometric diffs, the hash-chained audit ledger, and optional CUDA backends.
- **`talos-py`** compiles `talos-core` into the `talos_ci._native` extension module. Python wraps it in `talos_ci.vcs.TalosRepository`.
- **`talos_ci`** holds everything that runs in Python. Only the VCS and CLI are always installed. Pipelines, workers, the server, CAD tools and MCP are optional extras.
- **Clients** all use the same Python package or the server's HTTP API. The Workbench is one client of that API.

LapSim is a separate stack. `talos-lapsim` is a plain Rust crate, `talos-lapsim-py` packages it as `talosci-lapsim`, and the `lapsim` extra connects it to pipelines. It can also be installed without the VCS.

## Codebase map

| Path | What lives there |
| --- | --- |
| `crates/talos-core/` | Rust VCS engine, codecs, CUDA sources (`cuda/*.cu`), integration tests, benchmarks |
| `crates/talos-py/` | PyO3 bindings for `talos-core` (`talos_ci._native`) |
| `crates/talos-lapsim/` | Rust quasi-steady-state lap simulator and built-in tracks |
| `crates/talos-lapsim-py/` | Standalone `talosci-lapsim` Python package and `talos-lapsim` command |
| `python/talos_ci/` | CLI, repository wrapper, pipeline runner, workers, server, reports, MCP, remotes, updater |
| `web/` | React + Vite Workbench, Vitest unit tests, Playwright end-to-end tests |
| `tests/` | Python unit, integration and physics benchmark tests |
| `site/` | Showcase website, research pages and the `install.sh` installer |
| `docs/` | Deployment guide, plans and the `mesh-cells-v1` specification |
| `deploy/`, `Dockerfile`, `compose.yaml` | Container image and Compose stacks |
| `examples/workbench-plugin/` | Example third-party worker and Workbench viewer |
| `research/` | Reproduction guides and roadmap for published storage research |
| `docs-site/` | This documentation site (separate Astro Starlight project) |

## Guides in this section

1. [Local setup](/development/local-setup/): toolchains, `uv sync` extras, building the Rust and web parts, and running the same checks as CI.
2. [Architecture](/development/architecture/): how a command crosses Python, PyO3 and Rust, how pipelines call workers, how the server and Workbench connect, and where new code should go.
3. [Extending storage](/development/extending-storage/): adding or changing codecs, layouts, GPU paths and geometry diffs without breaking stored data.
4. [Pipelines and workers](/development/pipelines-and-workers/): the runner, `talos.yaml` schema, gates, cache keys, worker registration, executors and budgets.
5. [Workbench and API](/development/workbench-and-api/): server modes, routers, auth and roles, live run events, and the React app.
6. [Plugins and MCP](/development/plugins-and-mcp/): entry-point plugins, the example plugin, and how to add MCP tools safely.
7. [Testing and release](/development/testing-and-release/): CI jobs, test layout, the installer and update flow, and versioning.

:::tip[Read the plans for intent]
`docs/plans/PLAN.md`, `docs/plans/MESH_CODEC_PLAN.md` and `docs/plans/WORKBENCH_PLAN.md` record why the main design decisions were made. Treat them as design history. Where a plan and the code disagree, the code is current.
:::

## Related

- [Engineering handbook: repository model](/handbook/repository/)
- [Handbook reference](/handbook/reference/)
- [CLI reference](/reference/cli/)
- [Configuration reference](/reference/configuration/)
