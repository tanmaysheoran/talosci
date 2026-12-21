# Acceptance suite for each implementation

[Build order](README.md) · [Inspection contract](inspection.md) · [Storage gates](storage.md)

## Fixture recipe

Use `crates/talos-core/tests/fixtures/formats/<family>/<slug>/` for redistributable inputs and a small expected report. Record provenance, exact application/exporter release, relevant options, units, usage license, original length and hash. Store a generation recipe for large or restricted examples. Use synthetic provider responses for public CI and a separately authorized local run for vendor evidence. A mocked response alone cannot qualify a native reader.

Start with the leaf's positive example and adverse case. Build a second valid file from another version, a one-property edit, a truncated copy, a wrong-format file with a valid suffix and an identical copy renamed to an alias. Use independent geometry, field or report values from the originating application. Assert exact identifiers, topology and counts. Set numeric tolerances in source units from the exporter precision; record both tolerance and measured error. Avoid pixel-perfect checks for floating-point renderers.

## Required checks

| Surface | Add or extend | Assertions |
|---|---|---|
| Probe | `crates/talos-core/tests/engineering_formats.rs` and focused tests under the proposed `formats/<family>/` module | Mixed case, full suffix boundaries, empty/truncated samples, a competing format, unknown version, bounded probe and independence from registration order. |
| Repository | `crates/talos-core/tests/` integration target for this family | Add → commit → edit → commit → inspect older revision → restore into an empty destination. Compare every byte. Check stable old IDs, unchanged staging, no lock changes, no history mutation and expected merge conflict behavior. Repeat with the cache deleted and all optional readers absent. |
| Metadata | Rust reader tests plus `tests/integration/formats/<family>/test_fmt_<slug>.py` | Check the exact leaf keys, types, null reasons, counts before sampling, unit conversions, source attribution, reference resolution and a changed child with unchanged parent. A failed reader must leave the snapshot readable. |
| CLI and bindings | `python/talos_ci/vcs.py`, new CLI tests and Python integration tests | Verify JSON and text output, pinned revisions, absent provider, denied paths, oversize input and nonzero exit for a requested unavailable view. Verify bare install imports and original `talos mesh` commands. |
| HTTP | `tests/test_model_file_kinds.py`, `tests/integration/test_models.py`, `tests/integration/test_server_api.py` | Compare report with CLI. Test permissions on a warm cache, invalid selectors, missing and lazy children, no network, cancellation, provider timeout, malformed output, duplicate concurrent requests and old endpoints. |
| Workbench | `web/src/viewers/files/` unit tests and `web/e2e/models.spec.ts` or a focused sibling | Demonstrate the leaf's primary user action and expected selection. Verify keyboard alternative, bounded downloads, no change to old viewer priority, stale request cancellation, empty state, fallback, and source download where authorized. |
| Storage experiment | `crates/talos-core/tests/mesh_golden.rs`, `ugrid.rs`, new version-specific golden tests | Run [C6](storage.md) including memory and streaming decode, concurrent reads, corruption handling, sync, history, recovery and retained-storage benchmarks. Required only when changing storage. |

## Commands for a future implementation

Run from the repository root. Select relevant jobs from [CI](../../../.github/workflows/ci.yml). Use isolated environments for bare-install checks, the full Python suite with rebuilt bindings and architecture tooling. Keep the toolchain versions in CI authoritative.

```sh
cargo fmt --all -- --check
cargo clippy --workspace --exclude talos-py --exclude talos-lapsim-py --all-targets -- -D warnings
cargo test -p talos-core --test engineering_formats
cargo test -p talos-core --test mesh_golden --test ugrid
cargo test --workspace --exclude talos-py --exclude talos-lapsim-py
uv sync --locked --extra all --python 3.13
uv run --no-sync pytest tests/test_model_file_kinds.py tests/integration/test_models.py tests/integration/test_step_cad.py tests/integration/test_server_api.py
uv run --no-sync pytest
npm ci --prefix web
npm test --prefix web
npm run build --prefix web
npm run test:e2e --prefix web -- e2e/models.spec.ts e2e/geometry.spec.ts
npm ci --prefix docs-site
npm run build --prefix docs-site
```

Check the edited Rust binding is the one imported by Python; rebuild with the project's development toolchain if necessary. Install Playwright Chromium for browser tests. Update CLI help, README and handbook examples with the *tested* version range. Update [architecture YAML](../../ARCHITECTURE.yaml) after every change. Review changed source entries before `python scripts/quality/check.py --refresh`; finish with `python scripts/quality/check.py` and `git diff --check`.

## Decision record

Report the format ID, aliases, confirmed versions, supported view types, known gaps, fixture sources, pass/fail commands, provider prerequisites and any benchmark decision. Use separate claims for “recognized”, “metadata available”, “interactive preview verified” and “optimized storage verified”. Keep unproven aliases disabled. A dependency-only report is useful partial support; it does not complete a geometry acceptance test.
