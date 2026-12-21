# Talos repository maintainability

Approved 2026-12-21 against `main` at `0021ea6`.

## 2. Repository documentation and permanent development rules

### 2.1 Documentation structure

Introduce the following structure.

```text
talosci/
├── AGENTS.md
├── README.md
├── docs/
│   ├── ARCHITECTURE.yaml
│   ├── FUTURE_ENHANCEMENTS.md
│   ├── architecture/
│   │   ├── repository.yaml
│   │   ├── storage.yaml
│   │   ├── index.yaml
│   │   ├── history.yaml
│   │   ├── workspace.yaml
│   │   ├── merge.yaml
│   │   ├── remotes.yaml
│   │   ├── mesh.yaml
│   │   ├── polymesh.yaml
│   │   ├── cuda.yaml
│   │   ├── bindings.yaml
│   │   ├── cli.yaml
│   │   ├── server.yaml
│   │   ├── workbench.yaml
│   │   ├── pipelines.yaml
│   │   ├── workers.yaml
│   │   ├── lapsim.yaml
│   │   ├── agents.yaml
│   │   ├── research.yaml
│   │   └── tooling.yaml
│   └── plans/
│       ├── 2026-12-21-vcs-parity.md
│       └── 2026-12-21-maintainability.md
└── scripts/
    └── quality/
```

Preserve existing research roadmaps and historical design documents. Cross-reference them where relevant.

### 2.2 Root `AGENTS.md`

Create a permanent repository-level instruction file. None currently exists.

It will establish the following rules for future development.

| Rule | Requirement |
|---|---|
| File length | Target 350 physical lines per source file |
| Exceptions | 351–600 lines permitted with a documented architectural reason |
| Hard limit | 600 lines for first-party source |
| Organization | Separate responsibilities into cohesive modules |
| Comments | Remove ordinary explanatory comments and maintain their reasoning in architecture YAML |
| Architecture | Update the relevant architecture entries alongside implementation changes |
| Future work | Record deferred functionality with a date, reason and acceptance criteria |
| Testing | Add regression tests for fixes and behavior tests for new features |
| Compatibility | Preserve existing repository data, public interfaces and storage formats unless explicitly migrated |
| Dependencies | Keep the base VCS installation lightweight |
| Documentation | Update CLI help, README and documentation when behavior changes |

Additional instructions will prohibit artificial line compression, arbitrary numbered source partitions, generic dumping-ground utility modules and unnecessary abstractions introduced solely to satisfy the line limit.

### 2.3 Future enhancements

Create `docs/FUTURE_ENHANCEMENTS.md` as the canonical backlog for deferred functionality.

Add a short **Future enhancements** section to the README linking to it.

Every entry will contain:

- Stable identifier
- Date proposed
- Topic and priority
- Problem or motivation
- Proposed capability
- Reason for deferral
- Dependencies
- Acceptance criteria
- Status and eventual implementation reference

Preserve the original proposal date when updating entries. Record completion dates separately.

Seed the document with the following topics, dated **2026-12-21**.

| ID | Enhancement | Reason |
|---|---|---|
| P3-01 | Multiple worktrees | Run independent engineering experiments without duplicating entire repositories |
| P3-02 | Artifact blame | Identify who introduced a particular model revision |
| P3-03 | Parameter-level history | Trace individual engineering parameters across snapshots |
| P3-04 | Simulation-aware bisect | Locate the revision responsible for a performance regression |
| P3-05 | Sparse checkout | Materialize selected assemblies, studies or directories |
| P3-06 | Repository-wide integrity checking | Validate complete object, layout and chunk connectivity |
| P4-01 | Git import and export | Support migration and mixed engineering/software repositories |
| P4-02 | SSH transport | Support existing HPC and institutional infrastructure |
| P4-03 | Hooks and custom drivers | Enable organization-specific validation and merge behavior |
| P4-04 | Signed snapshots and tags | Establish independently verifiable authorship |
| P4-05 | Submodules | Reference independently versioned components and assemblies |
| P4-06 | Archive and bundle | Support portable releases and disconnected environments |
| P4-07 | Shallow and filtered clones | Reduce initial transfer requirements |
| P4-08 | Patch exchange | Support offline text-based review and change exchange |
| P4-09 | Advanced filesystem semantics | Preserve executable modes and symbolic links |
| P4-10 | Advanced search and ignore rules | Support historical content search, nested ignores and negation |

P3 and P4 are documented during this project and remain outside its implementation scope.

---

## 3. Architecture documentation system

### 3.1 Machine-readable architecture

Use YAML with a single entry point and per-subsystem documents.

The architecture reference should explain where behavior lives, how it works, why important decisions exist and what must remain true when modifying it.

The root document will contain the subsystem registry, dependency relationships, major execution flows and schema version.

Each subsystem document will contain entries following this structure.

```yaml
schema_version: 1

subsystem: repository

purpose: Manage workspace state and immutable snapshot history.

modules:
  - path: crates/talos-core/src/repo/checkout.rs

    responsibility: Materialize a revision into a working directory.

    types:
      - name: TalosRepo
        kind: struct

        methods:
          - name: checkout
            visibility: public

            purpose: Switch the workspace to a selected revision.

            inputs:
              - target_ref
              - lazy
              - force

            returns: Snapshot identifier

            logic:
              - Resolve the requested revision.
              - Inspect workspace changes and path collisions.
              - Verify required storage dependencies.
              - Prepare the workspace transition.
              - Publish the updated HEAD after successful materialization.

            invariants:
              - Untracked content must not be silently overwritten.
              - Failed checkout must preserve the previous workspace.

            dependencies:
              - index
              - storage
              - history

            tests:
              - checkout_preserves_untracked_files
              - checkout_recovers_after_interruption
```

This example describes the intended post-refactor implementation.

### 3.2 Documentation coverage

Document:

- Classes, structs, enums and traits.
- Public functions and methods.
- Important private algorithms and helpers.
- Repository data structures and persistent state.
- CLI-to-Rust execution paths.
- API endpoints and their underlying services.
- Storage encoding and reconstruction behavior.
- GPU memory ownership and unsafe Rust invariants.
- Simulation, caching and provenance behavior.
- Workbench components, state ownership and data flow.
- Failure conditions, recovery mechanisms and relevant tests.

Use qualified symbol names and file paths as references. Avoid manually maintained line numbers because they become stale after refactoring.

Split large subsystem documents into additional topical YAML files when necessary.

### 3.3 Architecture validation

Introduce development-only validation tooling using language-aware parsers.

- Python AST for Python definitions.
- Rust syntax parsing for Rust definitions and unsafe operations.
- TypeScript compiler APIs for TypeScript, React and JavaScript.
- Appropriate syntax parsers for CUDA, shell, CSS, HTML and Astro.

CI will validate that documented files and symbols exist, public symbol coverage is maintained, subsystem references resolve, and architectural entries contain meaningful descriptions.

Require explicit architectural documentation for every unsafe Rust block and FFI ownership boundary.

Keep architecture tooling outside Talos's runtime dependencies.

---

## 4. Repository-wide maintainability refactor

### 4.1 Current baseline

The current repository contains approximately 92,000 physical lines across 357 tracked source files in the main programming and presentation languages.

| Measurement | Current | Target |
|---|---:|---:|
| Files exceeding 350 lines | 80 | Only documented exceptions |
| Files exceeding 600 lines | 29 | 0 |
| Files exceeding 1,000 lines | 7 | 0 |
| Largest source file | 4,803 lines | 600 maximum |

### 4.2 Highest-priority refactoring

| Existing module | Lines | Proposed separation |
|---|---:|---|
| Workbench global stylesheet | 4,803 | Tokens, base styles, layout, navigation, forms, tables, viewers, charts, review, responsive styles |
| Rust repository engine | 3,121 | Repository lifecycle, staging, status, history, checkout, merge, locks, storage, synchronization, GC and tests |
| Python CLI | 1,652 | Workspace, history, branches, remotes, simulation, mesh, server, configuration and installation commands |
| Rust mesh engine | 1,483 | Encoding, decoding, inspection, reconstruction, geometry generation and tests |
| OpenFOAM worker | 1,234 | Case preparation, execution, monitoring, result parsing and field extraction |
| CAD viewport | 1,142 | Scene setup, rendering, controls, selection, overlays and resource cleanup |
| Server run management | 1,040 | Job lifecycle, scheduling, telemetry, logs, output access and WebSockets |
| Mesh face matching | 986 | Candidate generation, matching, validation and GPU dispatch |
| Model comparison viewport | 970 | Shared scene setup, comparison modes, synchronization and rendering |
| SQLite index | 899 | Schema, refs, staging, snapshots, layouts, locks and derivations |
| PyO3 bindings | 884 | Repository, history, mesh, storage, synchronization and audit bindings |

Apply the same review to every remaining oversized file.

### 4.3 Rust repository organization

Preserve `TalosRepo` as the public interface while distributing its implementation across responsibility-specific modules.

```text
repo/
├── mod.rs
├── types.rs
├── lifecycle.rs
├── paths.rs
├── config/
├── workspace/
│   ├── status.rs
│   ├── staging.rs
│   ├── checkout.rs
│   ├── hydrate.rs
│   ├── restore.rs
│   ├── transaction.rs
│   └── stash.rs
├── history/
│   ├── commit.rs
│   ├── log.rs
│   ├── revisions.rs
│   ├── branches.rs
│   ├── tags.rs
│   ├── reflog.rs
│   └── reset.rs
├── merge/
│   ├── engine.rs
│   ├── conflicts.rs
│   ├── structured.rs
│   ├── text.rs
│   └── sequencer.rs
├── sync/
├── storage/
├── locks.rs
├── lineage.rs
└── gc/
```

Keep internal implementation details private. Preserve existing imports through public re-exports.

### 4.4 Refactoring rules

- Separate behavior-preserving extraction from behavioral feature changes.
- Move large inline Rust test modules into focused test files.
- Retain the existing Python CLI entry point and plugin registration paths.
- Split PyO3 methods by subsystem using its multiple-method-block support.
- Preserve CSS ordering, routing, visual appearance and component behavior.
- Preserve CUDA entry points, embedded source registration and cache invalidation.
- Split static HTML into maintained source fragments with deterministic assembly and preserve its existing published output.
- Preserve research reproducibility and existing benchmark results.

Apply the policy to all first-party source, including tests, scripts, examples, research, frontend code, styling, CUDA and documentation-site components.

Exclude generated outputs, dependency lockfiles, third-party code, binary assets, datasets, recorded benchmark results and prose documentation.

### 4.5 Comment removal

Remove ordinary explanatory comments across first-party code after transferring useful reasoning into the corresponding architecture documents.

| Content | Treatment |
|---|---|
| Inline explanatory comments | Remove |
| Section-divider comments | Remove |
| Commented-out code | Remove |
| Algorithm explanations | Move to architecture YAML |
| Rust safety rationale | Move to architecture YAML with explicit symbol references |
| Internal descriptive docstrings | Move to architecture YAML |
| Public API documentation | Preserve |
| CLI help and runtime-consumed docstrings | Preserve |
| Shebangs and compiler directives | Preserve |
| Type-checker and lint directives | Preserve where necessary |
| Required attribution and notices | Preserve |
| Comments inside user data, fixtures and generated templates | Preserve as data |

Use syntax-aware transformations and verify behavior after each batch. Avoid regex-based bulk comment removal.

### 4.6 Enforcement

Introduce a CI quality check with a temporary migration baseline.

- New source files must comply immediately.
- Existing oversized files cannot grow while awaiting refactoring.
- Every migrated file must satisfy the permanent rules.
- Files over 350 lines must have a corresponding reason in architecture YAML.
- Files over 600 lines fail CI once migrated.
- The migration baseline must reach zero outstanding files before project completion.

See the [companion plan](2026-12-21-vcs-parity.md), [mesh codec roadmap](MESH_CODEC_PLAN.md) and [Workbench plan](WORKBENCH_PLAN.md).
