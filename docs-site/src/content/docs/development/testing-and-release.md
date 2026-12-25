---
title: Testing and release
description: CI jobs, where tests live, how to test storage changes, how the installer and updater work, and what to consider when versioning.
sidebar:
  order: 8
---

This page covers what CI checks, where each kind of test belongs, and how changes reach users. To run the checks locally, see [Local setup](/development/local-setup/).

## CI workflows

`.github/workflows/ci.yml` runs on pushes to `main` and on every pull request. It tests the host without plugins or sibling checkouts. A newer run cancels an older one for the same ref, except on `main`.

| Job | Runs on | What it checks |
| --- | --- | --- |
| `quality` | Ubuntu, Node 24 | Architecture registry and source policy with `scripts/quality/check.py`, its unit tests, and the `docs-site/` build |
| `rust` | `ubuntu-latest`, `ubuntu-24.04-arm`, `macos-latest` | `cargo fmt` and Clippy with `-D warnings` (Ubuntu x86 only), then `cargo test` for the workspace without the PyO3 crate, including cross-platform mesh golden vectors |
| `python` | Ubuntu | Check `talos init` and `talos status` in a bare install without optional modules. Sync `mcp`, `cad`, `fluent` and `sso`, then run Ruff, pytest, the synthetic archive histories, engineering fixture manifest checks and wheel inspection. |
| `web` | Ubuntu, Node 22.22 | `npm ci`, `npm run build`, Vitest and Playwright for the static demo, progressive models, engineering scenes and plugin loading |
| `site` | Ubuntu | `scripts/check-site.py`, ShellCheck on `site/install.sh` and `scripts/build-plugins.sh`, and `docker compose config` for the root, production and Docker-worker Compose files |
| `installer` | Ubuntu, macOS | Runs `site/install.sh` with `server cad` at the commit under test, checks that asking for a plugin without its packages fails and keeps that install, runs the installed commands, and checks that `.talos-install` records the commit |
| `workbench-server` | Ubuntu | Builds the container without plugins, creates an admin, pushes and clones a repository with the CLI, and runs `hosted.spec.ts`, then restarts without accounts and runs `standalone.spec.ts` |

`.github/workflows/cas-durability.yml` checks that acknowledged writes survive a sudden stop. Its first job compares the changed paths. If none of them can affect storage or publication, the last job reports that and passes. Otherwise it runs the full crash matrix. A manual run also uses the full matrix unless you list `cases`, which makes it a diagnostic run.

| Job | What it checks |
| --- | --- |
| `classify` | Whether the change touches storage, publication or the harness. An incomplete comparison selects the full matrix |
| `deterministic` | `talos-core` unit tests, including a fault at every persistence step, and the harness tests |
| `guest` | Builds one test binary, kernel and initial filesystem for all crash jobs |
| `crash` | Stops and recovers virtual machines on ext4 and XFS, in two shards each |
| `qualification` | Requires all 34 interruptions and the controls on each filesystem, for this revision |

`.github/workflows/plugins.yml` tests the host with all three plugins. A manual run builds from `tanmaysheoran/talosci-motorsports`, `tanmaysheoran/talosci-openfoam` and `tanmaysheoran/talosci-lapsim` by default. Set `TALOS_MOTORSPORT_REPOSITORY`, `TALOS_OPENFOAM_REPOSITORY` and `TALOS_LAPSIM_REPOSITORY` to select other repositories. Push and pull request runs require all three variables.

To reuse packages, dispatch the workflow with `artifact_run_id` set to a trusted run in this repository. The default `artifact_name` is `plugin-packages`, the artifact produced by the `packages` job. Override it for a differently named upload.

| Job | What it checks |
| --- | --- |
| `packages` | Builds or downloads the packages and checks that `uv.lock` accepts them |
| `python` | `pytest -v` with `--extra all`, and the lap simulator on its own without `talos_ci` |
| `installer` | Installs `motorsport` and `lapsim-only` from local packages on Ubuntu and macOS, then runs the rear-wing example |
| `workbench` | Builds the container with `TALOS_PLUGINS=motorsport`, checks `/api/plugins`, and runs `tests/workbench_smoke.py`, the standalone and hosted specs, and the static demo with lap replay |

`.github/workflows/talos-pr-gate.yml` is a reusable `workflow_call` workflow for engineering repositories. It runs `talos run`, `talos audit verify` and `talos report`, then posts the report on the pull request. `repo_dir` points to an initialized Talos repository relative to the caller's checkout. The workflow installs TalosCI from a separate checkout of `host_repository` (default `tanmaysheoran/talosci`) using its own lockfile. Set `host_ref` to a compatible commit or tag. It defaults to the caller's commit when the host calls itself and `main` otherwise.

By default the gate installs only `ci`. For solver stages, list the space-separated `components` and name a `plugin_artifact` uploaded by an earlier job in the same run. Set `design_pack: true` to upload the FSAE design pack, which needs `aero`.

## Test layout

| Area | Location | Notes |
| --- | --- | --- |
| Rust unit tests | `#[cfg(test)]` modules, plus `polymesh/tests.rs` and `polymesh/points/tests.rs` | Close to the code they cover |
| Durability tests | `cas/durability/tests.rs`, `cas/immutable/tests.rs`, `repo/tests/durability/`, `tests/integration/test_storage_durability.py`, `tests/integration/test_storage_failure_responses.py` | Order of sync, install and publication, with a fault at each step |
| Crash harness | `scripts/durability/`, `repo/tests/durability_guest.rs` | Whole-machine stops on ext4 and XFS. The harness has its own unit tests |
| Rust integration tests | `crates/talos-core/tests/` | `vcs_integration.rs`, `engineering_formats.rs`, `mesh_golden.rs`, `ugrid.rs`, `polymesh_vcs.rs`, `m6_measurements.rs` (ignored by default) |
| Rust benchmarks and studies | `crates/talos-core/benches/mesh_codec.rs`, `crates/talos-core/examples/` | Criterion benchmark, and polyMesh and CDC study programs used by `research/` and `scripts/` |
| Python unit tests | `tests/test_*.py` | Optional components, plugin loading and conflicts, updater, GPU preferences, file kinds, STL tools, polyMesh pairing and deltas |
| Python integration tests | `tests/integration/` | VCS end to end, pipelines, server API, plugin routes and assets, hosted Workbench, pull requests, uploads, remote workers, Docker runner, MCP, STEP CAD |
| Fixture plugin | `tests/plugins/talos_fixture/`, `tests/plugin_support.py` | A small plugin with its own workers, routes, report, example and web files. Host tests use it in place of real solvers |
| Web unit tests | `web/src/**/*.test.ts` | Vitest |
| Browser tests | `web/e2e/*.spec.ts` | Playwright. See [Workbench and API](/development/workbench-and-api/#tests) |
| Container smoke test | `tests/workbench_smoke.py` | Run against a live server in CI, not by pytest |

Solver tests live with the solvers:

| Repository | Tests |
| --- | --- |
| `talosci-lapsim` | Analytical skidpad and acceleration checks, deterministic lap times, track import and replay. `crates/talos-lapsim-py/tests/` runs without TalosCI installed |
| `talosci-motorsports` | Airfoil polars, wing geometry, reports, and the full rear-wing pipeline |
| `talosci-openfoam` | Case generation, field parsing and CFD studies. Real container runs need `TALOS_DOCKER_TESTS=1` |

A change to `WorkerSpec`, `talos_ci.plugins.v1` hooks, `globalThis.TalosWorkbench` or the diff helpers in `report/analysis.py` can break these plugins. Each plugin's CI pins a compatible TalosCI commit. Set `TALOS_HOST_REPOSITORY` and `TALOS_HOST_REF` in the plugin repository to test a different host. To test locally against your host checkout, follow each plugin's README.

`tests/test_polymesh_directory_delta.py` skips cases that need `target/release/examples/polymesh_delta`. Build that with `cargo build --release --locked -p talos-core --example polymesh_delta`.

## Testing storage and codec changes

Storage bugs corrupt data silently, so storage changes need more tests than other code. For a codec or store change ([Extending storage](/development/extending-storage/)), cover these cases:

1. **Byte-exact round trips.** Decode and compare every byte with the input, including edge cases such as signed zero, NaN payloads, both byte orders, trailers and padding. `ugrid.rs` builds inputs with NaNs and both byte orders as an example.
2. **Fallback.** Unsupported, ambiguous, oversized and unprofitable inputs must be stored as `raw-cdc` with the expected `fallback_reason`.
3. **Corruption.** Truncated chunks, flipped bits, wrong checksums and trailing data must fail before the destination file is replaced. `tests/test_polymesh_delta.py` parametrizes these cases.
4. **Determinism.** Layouts and chunk hashes must not depend on thread count. Golden vectors must match on all three CI platforms. `engineering_formats.rs` compares one-thread and four-thread output, and `mesh_golden.rs` holds the platform vectors.
5. **Repository flows.** Cover add, commit, checkout after GC, lazy clone and hydrate, and push and pull through a remote. `polymesh_vcs.rs` and `vcs_integration.rs` exercise these flows.
6. **GPU parity.** If you add a GPU path, show that its output matches the CPU and that it falls back when no library is available. `tests/test_gpu_preferences.py` covers preference handling. CI has no GPU, so CPU-only behavior is what CI checks.

### Testing durability

Most mistakes here never show up in a normal test, because data that was not synced is usually still readable. There are two layers:

- **Ordering tests** record each persistence step inside the process and check that every key was durable before something named it. `sweep` in `repo/tests/durability/faults.rs` repeats an operation and fails a different step each time. Use it for a new write path. A sweep can’t notice a step that was never written, so also add a test like those in `barriers.rs`: name the file that must be confirmed and check that the operation refuses to continue without it. These tests run with `cargo test -p talos-core --lib durability`.
- **Crash tests** run real operations in a virtual machine, kill the whole machine at a chosen point and boot a new one from a copy of its disk. Killing only the Talos process would leave the kernel’s cache intact, so it proves less.

The crash tests need Docker on x86-64 Linux. The container has QEMU, a kernel and the filesystem tools, and nothing is installed on your machine. The harness formats only new files that it created below `--output`. That directory must support direct I/O, so don’t use `tmpfs`.

```bash
mkdir -p target/durability
cargo test --locked -p talos-core --lib --no-run --message-format=json \
  --config profile.test.opt-level=1 > target/durability/cargo.json
scripts/durability/container.sh python3 scripts/durability/build_guest.py --cargo-messages target/durability/cargo.json

# One case, for debugging
scripts/durability/container.sh python3 scripts/durability/run.py --filesystem ext4 --case C03 --output target/durability/debug

# The full matrix and its verification
scripts/durability/container.sh python3 scripts/durability/run.py --filesystem ext4 --all --jobs 2 --output target/durability/full/ext4
scripts/durability/container.sh python3 scripts/durability/run.py --filesystem xfs --all --jobs 2 --output target/durability/full/xfs
python3 scripts/durability/verify.py --require-full --input target/durability/full
```

Each virtual machine uses up to 2 GiB of memory. The harness uses KVM when `/dev/kvm` is available and software emulation otherwise, which is much slower. If the host already has the tools, you can run the Python programs without the container.

Each case leaves a `record.json`, the event logs and the console output. The first failed case per filesystem also keeps its compressed disk image. `verify.py` starts from the expected list of cases, so missing evidence fails. It rejects evidence from uncommitted sources unless you pass `--allow-modified`, and that result is only diagnostic. If you add a case, update both `scripts/durability/cases.py` and `repo/tests/durability_guest/scenarios.rs`.

A passing matrix covers these kernels, filesystems and stop points. It doesn’t prove how a particular drive or network filesystem behaves when it loses power.

`proptest` is available as a dev dependency for property tests. `research/ROADMAP.md` lists the complete acceptance criteria used for published storage work.

## Installer and update flow

`site/install.sh` is published at `https://talosci.com/install.sh`. It runs these steps:

1. Checks for `curl`, `tar`, `gzip` and a C compiler, plus Node.js 22 or later for `server`, `sso` or `all`. It refuses to replace a `talos` link it did not create.
2. Downloads the GitHub source archive for `TALOS_REF` (default `main`) into a new directory under `TALOS_HOME` (default `~/.local/share/talosci`). For components with plugins, it copies the packages from `TALOS_PLUGIN_DIR`, or from the installation it is replacing, and accepts only the file names in `uv.lock`. `lapsim-only` needs just the solver package, not the source archive.
3. Downloads uv and Rust 1.88 or later into `$TALOS_HOME/tools` if they are missing. It never uses sudo. Then it runs `uv sync --locked --no-dev --python 3.13` with one `--extra` per component and builds `web/` if needed.
4. Writes `.talos-install` with `ref`, `commit`, `components` and `bin_dir`, links the commands into `TALOS_BIN_DIR` (default `~/.local/bin`), and only then removes the previous install.

To try the installer on unpublished code, pack a commit and pass the file by absolute path. A separate `TALOS_HOME` and `TALOS_BIN_DIR` keep it away from your own installation:

```bash
bash scripts/build-plugins.sh
git archive --prefix=talosci/ -o /tmp/talosci.tar.gz HEAD
TALOS_SOURCE_ARCHIVE=/tmp/talosci.tar.gz TALOS_PLUGIN_DIR="$PWD/wheels" \
  TALOS_HOME=/tmp/talos-home TALOS_BIN_DIR=/tmp/talos-bin \
  sh site/install.sh server motorsport
```

`python/talos_ci/updates.py` reads `.talos-install`:

- `talos install <component>` adds components and also updates to the latest commit on the recorded ref. `talos update` reinstalls with the same components and ref. Both download the current installer from `talosci.com` and run it.
- Once a day, after a command, `talos` checks the GitHub commits API in the background for a new commit on the recorded ref. The check is skipped when stderr is not a terminal, when `CI` is set, or when `TALOS_NO_UPDATE_CHECK` is set.
- A source checkout has no `.talos-install`. There, `talos install` prints the equivalent `uv sync --extra` command, and `talos update` tells the user to `git pull` and re-run `uv sync`.

:::caution[Changing the installer]
Installed copies run the published `install.sh` whenever users update, so a change to the installer affects every existing install once the site serves it. `scripts/check-site.py` fails if `EXTRAS` in `install.sh` or the component picker in `site/index.html` drift from the extras in `pyproject.toml`. Keep `MIN_RUST` and `MIN_NODE` in line with the lockfiles.
:::

## Versioning

Host version `0.3.0` covers the Cargo workspace (`talos version` prints `talos-core`'s Cargo version), the `talosci` Python package, and the web and docs packages. The FastAPI app and the MCP server report the same version as the Rust core.

Plugins have their own versions:

| Package | Version | Requires |
| --- | --- | --- |
| `talosci-motorsport` | `0.3.0` | `talosci[ci]>=0.3,<0.4` |
| `talosci-openfoam` | `0.3.0` | `talosci[ci]>=0.3,<0.4` |
| `talosci-lapsim-plugin` | `0.3.0` | `talosci[ci]>=0.3,<0.4`, `talosci-lapsim==0.2.1` |
| `talosci-lapsim` | `0.2.1` | Nothing. The standalone solver does not depend on TalosCI |

The host extras pin exact plugin versions, and `uv.lock` records their file names. For a plugin release, update the pin in `pyproject.toml`, run `scripts/build-plugins.sh`, then `uv lock`. For a new host minor version, widen each plugin's range first. Releases use annotated `vX.Y.Z` tags, and the installer tracks a branch, tag or commit through `TALOS_REF`.

Some compatibility contracts matter more than version numbers:

- **Index schema v3** is required when writing repositories upgraded by TalosCI `0.2.1` or later. Back up the project and upgrade all writers; see [Upgrade and recovery](/handbook/restore/#upgrade-and-recovery).
- **Encoding names** such as `mesh-cells-v1` decide whether a client can read stored data.
- **Worker names and digests** decide whether cached derivations are reused. They now live in the plugin repositories and must stay the same there unless results change.
- **The plugin entry-point group** `talos_ci.plugins.v1`, its manifest keys, and `globalThis.TalosWorkbench` are the plugin API. Add to them freely. Changing or removing something needs a new group version.
- **The audit domain tag** (`talos-audit-v1`) and the derivation-key inputs decide whether existing ledgers and caches still verify and match.

Call out changes to any of these in the pull request description.

## Documentation sites

- `docs-site/` is a separate Astro Starlight project with its own `package.json`. Use `npm --prefix docs-site run dev` locally and `npm --prefix docs-site run build` for a static build in `docs-site/dist`. The `quality` CI job builds it.
- `site/` is the static showcase site, with research pages and the installer. CI checks it with `scripts/check-site.py`.

Neither site has a deployment workflow in this repository.

## Related

- [Local setup](/development/local-setup/)
- [Extending storage](/development/extending-storage/)
- [Handbook: reference](/handbook/reference/)
- [CLI reference](/reference/cli/)
