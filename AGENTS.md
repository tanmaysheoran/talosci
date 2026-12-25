# Working on Talos

## Architecture reference

- Start every task with [the architecture registry](docs/ARCHITECTURE.yaml). Follow `flows` and `subsystems` to the owning `document` and `inventory`. Use those to locate entry points, routes, tests and dependencies before searching the repository. Verify the relevant code before editing it.
- After every change, including changes to tests, configuration, tooling, documentation or plans, update the architecture YAML in the same change set. Keep `docs/ARCHITECTURE.yaml` current for navigation, flows and dependencies, and `docs/architecture/<subsystem>.yaml` current for ownership, behavior, invariants, safety and tests. Correct stale references you encounter. Use repository paths and qualified symbols, never line numbers.
- Keep proposed work clearly separate from implemented behavior. Follow `planning_references` for [detailed enhancement plans](docs/future%20enhancement%20plans/README.md). Link to the relevant document for planning or documentation changes. Describe the current system and where to find it; avoid change logs and timestamp-only edits.
- Before handing off, check the architecture entries against the final diff and run the registry checks below. Refreshing generated inventories alone does not update the hand-maintained reference.

## Implementation

- Keep each first-party source file near 350 physical lines. At 351–600 lines document the architectural reason in the subsystem's `length_exceptions`. The hard limit is 600. Apply it to tests, scripts, examples, CUDA, research, frontend styles and site components. Exclude generated outputs, dependencies, lockfiles, assets, datasets, recorded results and prose.
- Separate cohesive responsibilities. Avoid line compression, numbered partitions, generic utility modules and abstractions introduced just to meet a length limit. Keep extraction independently reviewable.
- Put algorithm explanations, private implementation notes, safety reasoning and FFI ownership in architecture YAML. Remove ordinary commentary, section dividers, commented-out code and internal descriptive docstrings. Preserve public API docs, runtime help, required notices, shebangs, compiler and lint directives, and literal fixture or template data.
- Add regression tests for fixes and behavior tests for features. Preserve public interfaces, historical object identities, codecs, audit receipts, CLI entry points, plugins and offline operation. Use explicit, versioned migrations with a tested backup path.
- Guard workspace changes and reference publication through the repository engine. Respect untracked files, lock owners, lazy state, recovery windows, pending operations and hosted permissions. Preserve provenance through rewrites and validate changed engineering inputs afresh.
- Keep optional solver, server, GPU and development dependencies out of the base VCS installation. Keep core semantics in Rust, transport in backend adapters and presentation in CLI or Workbench.
- Update CLI help, README and the handbook for changed behavior. Record deferred capabilities in [future enhancements](docs/FUTURE_ENHANCEMENTS.md) with a stable ID, original date, motivation, scope, priority, dependency, reason, acceptance criteria and status. Add completion dates and references separately.

## Checks

From the root, install the development requirements from `scripts/quality/requirements.txt` in a separate Python 3.13 environment and use `npm ci --prefix web`. Run `python scripts/quality/check.py`. After reviewing changed source entries use `--refresh` to update the derived symbol and route inventories. Rebuild the published homepage with `python scripts/quality/assemble.py` after changing fragments.

Run the applicable commands from [CI](.github/workflows/ci.yml), including Rust formatting, Clippy, Rust tests, Python tests with rebuilt bindings, Workbench build and tests, and the docs build. Check historical codec fixtures whenever storage or mesh behavior changes.

## Wrap up

- Before large builds or tests, check free space with `df -h .` and record which output directories already exist. Prefer a private `CARGO_TARGET_DIR` and separate scratch directories for one-off runs.
- After verification, stop temporary processes you started. Remove disposable outputs you created, including Rust debug and incremental builds, test environments, package staging directories and scratch copies. Remove `target/debug` as a whole only if this task created it and no other build, process or installed tool depends on it.
- Verify ownership and resolved paths before removal. Skip shared, linked, mounted, locked or uncertain paths. Preserve source, user files, installed tools, release deliverables, datasets, benchmark results, durability evidence and recovery data. Never run a blanket clean or global cache or Docker prune as part of wrap-up.
- Check `git status --short` and free space again. Report significant space recovered and any large outputs retained, with the reason.
