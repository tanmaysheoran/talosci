---
title: Testing and release
description: CI jobs, where tests live, how to test storage changes, how the installer and updater work, and what to consider when versioning.
sidebar:
  order: 8
---

This page covers what CI checks, where each kind of test belongs, and how changes reach users. To run the checks locally, see [Local setup](/development/local-setup/).

## CI workflows

`.github/workflows/ci.yml` runs on pushes to `main` and on every pull request. A newer run cancels an older one for the same ref, except on `main`.

| Job | Runs on | What it checks |
| --- | --- | --- |
| `rust` | `ubuntu-latest`, `ubuntu-24.04-arm`, `macos-latest` | `cargo fmt` and Clippy with `-D warnings` (Ubuntu x86 only), then `cargo test` for the workspace without the PyO3 crates, including cross-platform mesh golden vectors |
| `python` | Ubuntu | A bare `--no-dev` install must not contain optional modules and must run `talos init` and `talos status`. Then `uv sync --extra all`, Ruff, `pytest -v`, and a standalone LapSim install without `talos_ci` |
| `web` | Ubuntu, Node 22.22 | `npm ci`, `npm run build`, Vitest, and Playwright on the static demo specs |
| `site` | Ubuntu | `scripts/check-site.py`, `shellcheck site/install.sh`, and `docker compose config` for the root, production and Docker-worker Compose files |
| `installer` | Ubuntu, macOS | Runs `site/install.sh` with `server cad` and with `lapsim-only` at the commit under test, runs the installed commands, and checks that `.talos-install` records the commit |
| `workbench-server` | Ubuntu | Builds the container, creates an admin, syncs a demo repo with `tests/workbench_smoke.py`, and runs `hosted.spec.ts`, then restarts without accounts and runs `standalone.spec.ts` |

`.github/workflows/talos-pr-gate.yml` is a reusable `workflow_call` workflow for engineering repositories that use TalosCI. It runs `talos run`, `talos audit verify` and `talos report`, then posts the report on the pull request. It does not test this codebase.

## Test layout

| Area | Location | Notes |
| --- | --- | --- |
| Rust unit tests | `#[cfg(test)]` modules, plus `polymesh/tests.rs` and `polymesh/points/tests.rs` | Close to the code they cover |
| Rust integration tests | `crates/talos-core/tests/` | `vcs_integration.rs`, `engineering_formats.rs`, `mesh_golden.rs`, `ugrid.rs`, `polymesh_vcs.rs`, `m6_measurements.rs` (ignored by default) |
| Rust benchmarks and studies | `crates/talos-core/benches/mesh_codec.rs`, `crates/talos-core/examples/` | Criterion benchmark, and polyMesh and CDC study programs used by `research/` and `scripts/` |
| Python unit tests | `tests/test_*.py` | Optional components, updater, GPU preferences, file kinds, STL tools, polyMesh pairing and deltas |
| Python integration tests | `tests/integration/` | VCS end to end, pipelines, server API, hosted Workbench, pull requests, uploads, remote workers, MCP, OpenFOAM, STEP CAD |
| Physics benchmarks | `tests/benchmarks/test_physics_benchmarks.py` | Analytical skidpad and acceleration checks, airfoil polars, deterministic lap times and derivation keys |
| LapSim package | `crates/talos-lapsim-py/tests/` | Plain `unittest`, run without the VCS installed |
| Web unit tests | `web/src/**/*.test.ts` | Vitest |
| Browser tests | `web/e2e/*.spec.ts` | Playwright. See [Workbench and API](/development/workbench-and-api/#tests) |
| Container smoke test | `tests/workbench_smoke.py` | Run against a live server in CI, not by pytest |

Some tests are opt in:

- Real Docker and OpenFOAM tests in `tests/integration/test_cfd_studies.py` and `test_openfoam_fields.py` run only with `TALOS_DOCKER_TESTS=1`.
- `tests/test_polymesh_directory_delta.py` skips cases that need `target/release/examples/polymesh_delta`. Build it with `cargo build --release --locked -p talos-core --example polymesh_delta`.

## Testing storage and codec changes

Storage bugs corrupt data silently, so storage changes need more tests than other code. For a codec or store change ([Extending storage](/development/extending-storage/)), cover these cases:

1. **Byte-exact round trips.** Decode and compare every byte with the input, including edge cases such as signed zero, NaN payloads, both byte orders, trailers and padding. `ugrid.rs` builds inputs with NaNs and both byte orders as an example.
2. **Fallback.** Unsupported, ambiguous, oversized and unprofitable inputs must be stored as `raw-cdc` with the expected `fallback_reason`.
3. **Corruption.** Truncated chunks, flipped bits, wrong checksums and trailing data must fail before the destination file is replaced. `tests/test_polymesh_delta.py` parametrizes these cases.
4. **Determinism.** Layouts and chunk hashes must not depend on thread count. Golden vectors must match on all three CI platforms. `engineering_formats.rs` compares one-thread and four-thread output, and `mesh_golden.rs` holds the platform vectors.
5. **Repository flows.** Cover add, commit, checkout after GC, lazy clone and hydrate, and push and pull through a remote. `polymesh_vcs.rs` and `vcs_integration.rs` exercise these flows.
6. **GPU parity.** If you add a GPU path, show that its output matches the CPU and that it falls back when no library is available. `tests/test_gpu_preferences.py` covers preference handling. CI has no GPU, so CPU-only behavior is what CI checks.

`proptest` is available as a dev dependency for property tests. `research/ROADMAP.md` lists the complete acceptance criteria used for published storage work.

## Installer and update flow

`site/install.sh` is published at `https://talosci.com/install.sh`. It runs these steps:

1. Checks for `curl`, `tar`, `gzip` and a C compiler, plus Node.js 22 or later for `server`, `sso` or `all`. It refuses to replace a `talos` link it did not create.
2. Downloads uv and Rust 1.88 or later into `$TALOS_HOME/tools` if they are missing. It never uses sudo.
3. Downloads the GitHub source archive for `TALOS_REF` (default `main`) into a new directory under `TALOS_HOME` (default `~/.local/share/talosci`). It runs `uv sync --locked --no-dev --python 3.13` with one `--extra` per component and builds `web/` if needed. `lapsim-only` installs only `crates/talos-lapsim-py`.
4. Writes `.talos-install` with `ref`, `commit`, `components` and `bin_dir`, links the commands into `TALOS_BIN_DIR` (default `~/.local/bin`), and only then removes the previous install.

`python/talos_ci/updates.py` reads `.talos-install`:

- `talos install <component>` adds components and also updates to the latest commit on the recorded ref. `talos update` reinstalls with the same components and ref. Both download the current installer from `talosci.com` and run it.
- Once a day, after a command, `talos` checks the GitHub commits API in the background for a new commit on the recorded ref. The check is skipped when stderr is not a terminal, when `CI` is set, or when `TALOS_NO_UPDATE_CHECK` is set.
- A source checkout has no `.talos-install`. There, `talos install` prints the equivalent `uv sync --extra` command, and `talos update` tells the user to `git pull` and re-run `uv sync`.

:::caution[Changing the installer]
Installed copies run the published `install.sh` whenever users update, so a change to the installer affects every existing install once the site serves it. `scripts/check-site.py` fails if `EXTRAS` in `install.sh` or the component picker in `site/index.html` drift from the extras in `pyproject.toml`. Keep `MIN_RUST` and `MIN_NODE` in line with the lockfiles.
:::

## Versioning

TalosCI `0.2.1` coordinates the Cargo workspace (`talos version` prints `talos-core`'s Cargo version), the `talosci` and `talosci-lapsim` Python packages, the web and docs packages, the FastAPI app, and the MCP server. The `lapsim` extra pins `talosci-lapsim==0.2.1`, so a LapSim version bump must update that pin. Releases use annotated `vX.Y.Z` tags, and the installer tracks a branch, tag or commit through `TALOS_REF`.

Some compatibility contracts matter more than version numbers:

- **Index schema v3** is required when writing repositories upgraded by TalosCI `0.2.1`. Back up the project and upgrade all writers; see [Upgrade and recovery](/handbook/restore/#upgrade-and-recovery).
- **Encoding names** such as `mesh-cells-v1` decide whether a client can read stored data.
- **Worker digests** decide whether cached derivations are reused.
- **The audit domain tag** (`talos-audit-v1`) and the derivation-key inputs decide whether existing ledgers and caches still verify and match.

Call out changes to any of these in the pull request description.

## Documentation sites

- `docs-site/` is a separate Astro Starlight project with its own `package.json`. Use `npm --prefix docs-site run dev` locally and `npm --prefix docs-site run build` for a static build in `docs-site/dist`. CI does not build it yet.
- `site/` is the static showcase site, with research pages and the installer. CI checks it with `scripts/check-site.py`.

Neither site has a deployment workflow in this repository.

## Related

- [Local setup](/development/local-setup/)
- [Extending storage](/development/extending-storage/)
- [Handbook: reference](/handbook/reference/)
- [CLI reference](/reference/cli/)
