# Talos VCS — Git workflow parity and codebase maintainability

**Planning date:** 2026-12-21
**Baseline:** `main` at `0021ea6`
**Coverage:** P0, P1, P2, repository-wide refactoring, architecture documentation and contributor standards.

## 1. Objectives

Make Talos dependable enough to serve as the primary version control system for an engineering team while preserving its native storage, geometry, simulation and provenance capabilities.

The completed work should allow engineers to:

- Recover accidentally deleted branches and discarded work.
- Collaborate without silently overwriting another engineer's revisions.
- Stage, inspect, undo and reorganize changes before committing.
- Maintain clean branch histories through interactive rebasing, cherry-picking and squashing.
- Manage engineering releases through branches and tags.
- Understand the implementation through a maintained, machine-readable architecture reference.

Deliver the work incrementally. Each milestone must leave Talos usable, tested and independently releasable.

---

## 5. P0 — Data safety and recovery

**Goal:** Prevent silent loss of workspace content and committed history.

### P0.1 — Transactional workspace operations

Create a shared Rust implementation for operations that change tracked files, staging, HEAD or branch references.

Use it for checkout, pull, merge, restore, reset, stash and subsequent history operations.

Each operation will:

1. Resolve and validate the target revision.
2. Calculate all paths that will be created, modified or removed.
3. Check locks, local changes, untracked collisions and filesystem boundaries.
4. Verify required artifacts, layouts and available chunks.
5. Prepare changed files and record recovery information.
6. Apply filesystem changes.
7. Publish index and reference changes.
8. Complete the operation and remove temporary state.

Use durable operation records, repository-level write coordination and recoverable filesystem transitions. Preserve previous content until successful completion.

On interruption, reopening the repository must complete or roll back the operation deterministically. If external changes prevent safe recovery, preserve both versions and report the conflict.

Avoid copying entire multi-gigabyte workspaces. Reuse content-addressed objects and retain only affected workspace content.

### P0.2 — Safe checkout and hydration

Fix the reproduced overwrite behavior.

- Refuse checkout when an untracked file would be overwritten.
- Detect directory/file collisions and unsafe symbolic-link traversal.
- Preserve unrelated untracked files.
- Protect modified files during hydration.
- Distinguish lazy, missing, deleted and modified artifacts.
- Require explicit destructive intent before discarding tracked edits.
- Never silently discard unrelated untracked content through `--force`.
- Reject cloning into a nonempty destination.

Apply identical safeguards to fast-forward merges and pulls.

### P0.3 — Safe remote synchronization

All ordinary pushes must be fast-forward updates or new branch creation.

| Backend | Protection |
|---|---|
| Filesystem and supported NFS mounts | Per-reference locking, expected-tip comparison and atomic replacement |
| S3-compatible storage | Conditional reference writes using the observed ETag, following [S3 conditional write semantics](https://docs.aws.amazon.com/AmazonS3/latest/userguide/conditional-writes.html) |
| Hosted HTTP | Existing server-side compare-and-swap strengthened with consistent ancestry and authorization checks |

Implement a common remote capability contract covering reference discovery, expected-tip updates, object transfer and conditional writes.

Reject stale updates and unsupported conditional-write environments. Never fall back to unconditional reference replacement.

Ensure lazy repositories can push when required chunks already exist remotely. Report unavailable dependencies before publishing a reference.

Bring filesystem, S3 and HTTP pull behavior into alignment, including `--merge`, dirty-workspace checks and lazy materialization.

### P0.4 — Reflog and reference recovery

Introduce a persistent SQLite reference history.

Record branch creation, deletion, movement, checkout, merges, resets, rebases, amended commits and remote-tracking changes.

Each record contains the reference, previous snapshot, new snapshot, actor, timestamp, operation and reason.

```bash
talos reflog
talos reflog main
talos reflog --all
talos reflog --json
talos branch recovered-work HEAD@{3}
```

Record reference changes and reflog entries within the same index transaction.

Keep the existing immutable audit ledger responsible for provenance. Use a durable pending-event mechanism to reconcile successful reference changes with audit receipts after interruptions.

### P0.5 — Garbage collection retention

Introduce a configurable recovery window.

```toml
[gc]
retention_days = 30
```

```bash
talos gc --dry-run
talos gc
talos gc --prune=now
talos config gc.retention_days 60
```

Retain abandoned revisions for 30 days by default, measured from when their references were removed or moved.

GC must protect:

- Current branches, tags and detached HEAD.
- Staged artifacts.
- Unexpired reflog entries.
- Stashes and their dependencies.
- Pending merges, rebases and other operations.
- Open pull requests and active simulation runs.
- Active transfers and scratch workspaces.
- Referenced derivations, layouts and shared chunks.

The same protection must apply whether GC runs through the CLI, Python API or Workbench.

Abort collection when required reachability information cannot be read reliably.

Immediate pruning bypasses retention only. It must preserve live dependencies, require explicit confirmation for actual deletion, and remain restricted to administrators on hosted repositories.

### P0.6 — Safe branch deletion

```bash
talos branch -d experiment
talos branch -D experiment
```

- `-d` refuses to delete unmerged work.
- `-D` explicitly permits deletion of an unmerged branch.
- Prevent deletion of the active branch or a branch involved in an unfinished operation.
- Enforce hosted branch protection.
- Record deletions in the reflog.
- Allow recovery during the retention window.

### P0.7 — Merge cancellation

```bash
talos merge --abort
talos merge --continue
```

Persist the original HEAD, incoming snapshot, affected paths and pre-merge workspace state.

Aborting must restore the original state and remove pending merge metadata. Continuing must reject unresolved conflicts.

Block unrelated operations from accidentally consuming stale merge state. Preserve compatibility with existing pending `MERGE_HEAD` repositories by detecting and explicitly recovering legacy operations.

### P0 acceptance criteria

- All six previously reproduced safety issues have regression tests and are fixed.
- Concurrent pushes cannot silently replace another engineer's history.
- Interrupted operations preserve recoverable data.
- Deleted revisions remain recoverable for the configured period.
- GC preserves active engineering studies and reviews.
- Existing repositories open without rewriting their historical snapshots.

---

## 6. P1 — Everyday engineering workflows

**Goal:** Make routine repository operations complete and predictable.

### P1.1 — Workspace and staged diffs

```bash
talos diff
talos diff --staged
talos diff HEAD
talos diff main experiment
talos diff -- params/wing.yaml
talos diff --stat
talos diff --name-only
talos diff --json
```

Support the following comparisons.

| Command | Comparison |
|---|---|
| `talos diff` | Staging area against workspace |
| `talos diff --staged` | HEAD against staging area |
| `talos diff HEAD` | HEAD against workspace |
| `talos diff A B` | Two committed revisions |

Add unified text diffs, exact-content rename detection, file filtering and summary statistics.

Retain YAML parameter differences, STL geometry comparisons and existing heatmaps.

Avoid unnecessarily ingesting workspace files into permanent storage during read-only comparisons.

### P1.2 — Improved staging

```bash
talos add -A
talos add -u
talos add -p params/wing.yaml
talos unstage params/wing.yaml
talos unstage --all
```

Introduce interactive hunk staging for eligible text files.

- Display individual changes.
- Support accept, reject, split, accept remaining, reject remaining and quit.
- Preserve unstaged changes on disk.
- Detect concurrent file edits before recording selected changes.
- Preserve line endings and final newline behavior.
- Keep CAD, meshes and other non-mergeable engineering artifacts whole.

Expose hunk discovery and selection through the Python API using stable content-based identifiers.

### P1.3 — Restore and reset

```bash
talos restore cad/wing.step
talos restore --source main cad/wing.step
talos restore --staged params/wing.yaml

talos reset --soft HEAD~1
talos reset --mixed HEAD~1
talos reset --hard HEAD~1
```

| Operation | HEAD | Staging | Workspace |
|---|---|---|---|
| Restore | Unchanged | Unchanged by default | Selected paths restored |
| Soft reset | Moves | Preserved | Preserved |
| Mixed reset | Moves | Reset | Preserved |
| Hard reset | Moves | Reset | Restored |

Use mixed reset as the default. Preserve recovery information for destructive operations and protect untracked files.

Support `HEAD~n`, `HEAD^n`, short snapshot identifiers and reflog revision expressions through one shared resolver.

### P1.4 — Revert

```bash
talos revert <snapshot>
talos revert <snapshot> --no-commit
talos revert --continue
talos revert --abort
```

Apply the inverse of a snapshot's changes against the current tree.

Create a new snapshot by default, preserving existing history. Require an explicit mainline parent when reverting merge snapshots.

Reuse structured conflict handling and binary version selection.

### P1.5 — Stash

```bash
talos stash push -m "Alternative flap geometry"
talos stash push -u
talos stash list
talos stash show stash@{0}
talos stash apply stash@{0}
talos stash pop
talos stash drop stash@{0}
talos stash clear
```

Store the original base, staged changes, unstaged changes and optionally untracked files as private content-addressed state.

Preserve staging distinctions when requested. Exclude stashes from normal branch history and remote synchronization.

A conflicting `pop` must retain its stash until successful application.

Dropped stashes follow the recovery retention policy.

### P1.6 — Fetch

```bash
talos fetch
talos fetch origin
talos fetch origin experiment
talos fetch --all
talos fetch --prune
talos fetch --lazy
```

Separate downloading history from integrating it.

Fetch updates remote-tracking references without modifying local branches, staging or workspace files.

Rebuild pull around fetch followed by explicit integration.

Provide consistent lazy behavior across filesystem, S3 and HTTP, including retrieval of missing chunks during hydration.

### P1.7 — File operations and inspection

```bash
talos rm cad/obsolete.step
talos rm --cached results.csv
talos mv cad/wing.step cad/rear-wing.step

talos show HEAD
talos show HEAD:params/wing.yaml
talos show main:cad/wing.step --out previous.step

talos log -- params/wing.yaml
talos log --author tanmay
talos log --since 2026-12-01
talos log --grep "flap"
talos log main..experiment
```

Support safe file removal, movement, historical inspection and filtered history.

Prevent binary output from being accidentally printed to an interactive terminal. Support explicit file output and machine-readable metadata.

### P1 acceptance criteria

An engineer can stage selected text changes, inspect exactly what will be committed, temporarily save unfinished models, restore historical artifacts, undo mistakes and inspect remote revisions without changing the current workspace.

---

## 7. P2 — Collaboration and history management

**Goal:** Support professional team workflows and controlled history rewriting.

### P2.1 — General-purpose text merging

Introduce a deterministic three-way text merge engine for eligible UTF-8 source and documentation files.

| Artifact | Merge behavior |
|---|---|
| YAML and JSON | Existing structured, key-aware merge |
| Ordinary text | Line-based three-way merge |
| CAD and engineering meshes | Explicit whole-artifact resolution |
| Unknown binary | Explicit whole-artifact resolution |

```bash
talos merge experiment
talos merge --ff-only experiment
talos merge --no-ff experiment
talos merge --squash experiment

talos resolve file.txt --ours
talos resolve file.txt --theirs
talos resolve file.txt --manual
```

Allow edited text resolutions to be staged directly. Preserve the existing binary conflict workflow.

Squash merges stage the combined result without creating a second-parent relationship.

### P2.2 — Shared operation sequencer

Implement one persistent operation sequencer supporting cherry-pick, revert and rebase.

Store:

- Original branch and HEAD.
- Ordered pending operations.
- Completed operations.
- Current conflict state.
- Old-to-new snapshot mappings.
- Recovery references.

Support interruption, restart, continue, skip and abort where applicable.

Prevent simultaneous incompatible operations.

### P2.3 — Cherry-pick and amend

```bash
talos cherry-pick <snapshot>
talos cherry-pick A..B
talos cherry-pick --no-commit
talos cherry-pick --continue
talos cherry-pick --skip
talos cherry-pick --abort

talos commit --amend
talos commit --amend -m "Corrected dimensions"
talos commit --amend --no-edit
```

Create replacement immutable snapshots while retaining the original revisions through recovery references.

Preserve original author attribution where appropriate and record the operator responsible for the change.

### P2.4 — Rebase and interactive history editing

```bash
talos rebase main
talos rebase --onto main old-base experiment
talos rebase -i HEAD~5
talos rebase --continue
talos rebase --skip
talos rebase --abort
```

Provide an editable operation list.

```text
pick     a81b23 Baseline geometry
reword   b71c45 Adjust flap angle
squash   c91d22 Correct flap angle
fixup    d19e82 Minor correction
edit     e27a31 Update endplate
drop     f11b32 Temporary experiment
```

Support reordering, picking, rewording, editing, squashing, fixing up and dropping snapshots.

Use the configured editor with `VISUAL` and `EDITOR` fallback. Expose the same operation list through a structured Python API for noninteractive consumers.

Validate the complete operation list before execution.

Limit this phase to linear replay. Reject replay ranges containing merge commits with an actionable explanation. Record merge-preserving rebase as a future enhancement.

### P2.5 — Engineering provenance during rewrites

History editing must preserve Talos's engineering integrity.

- Existing snapshots and audit receipts remain immutable.
- Record relationships between original and replacement snapshots.
- Preserve original authorship and record rewrite actors separately.
- Preserve simulation results only when the resulting tree and associated validated inputs remain identical.
- Invalidate inherited gate results when the resulting engineering inputs change.
- Never duplicate historical compute expenditure during history rewriting.
- Mark revisions requiring fresh validation explicitly.
- Prevent stale approvals or previous CI results from satisfying merge requirements on rewritten revisions.

### P2.6 — Branch management and tracking

```bash
talos branch experiment main
talos branch -m experiment aero-study
talos branch -a
talos branch -r
talos branch -vv

talos switch experiment
talos switch -c experiment

talos push -u origin experiment
talos branch --set-upstream-to origin/experiment
talos branch --unset-upstream
```

Maintain upstream relationships per local branch.

Extend status with ahead, behind, diverged and upstream-missing information.

Use upstream configuration for default push and pull behavior while preserving current explicit remote and branch arguments.

### P2.7 — Force-with-lease

```bash
talos push --force-with-lease origin experiment

talos push \
  --force-with-lease=experiment:<expected-snapshot> \
  origin experiment
```

Support conditional history replacement on all three backend families.

- Use the previously observed remote-tracking tip as the default lease.
- Reject missing or stale leases.
- Require the remote reference to match at publication time.
- Preserve the displaced snapshot in recovery history.
- Record the actor, previous tip, replacement tip and reason.
- Reject unconditional force pushes.
- Block history replacement on protected branches, including `main` and `master`.

Hosted servers enforce protection authoritatively.

Filesystem and S3 remotes enforce protection through the Talos client and conditional updates. Document that these checks cannot prevent direct storage modifications by users with independent write access.

### P2.8 — Release tags

```bash
talos tag
talos tag v1.0.0
talos tag v1.0.0 <snapshot>
talos tag -a baseline-2026 -m "Validated baseline"
talos tag -d baseline-2026
talos tag --list

talos push origin --tags
talos fetch origin --tags
```

Implement independent lightweight and annotated tags.

Annotated tags contain target snapshot, creator, creation date and message.

Preserve existing `commit --tag` behavior and legacy snapshot tag metadata. Use live tag references for current tag resolution and listing.

Prevent accidental replacement of existing tags. Require explicit deletion and recreation for intentional changes.

Signing remains in P4.

### P2.9 — Workbench integration

Extend the existing Workbench with shared collaboration workflows.

- Searchable and filterable snapshot history.
- Individual file history and historical downloads.
- Branch creation, rename and safe deletion.
- Release tag listing, creation and deletion.
- Conventional text diffs alongside engineering diffs.
- Merge strategy selection.
- Manual text conflict resolution.
- Recovery history and administrator-controlled garbage collection.
- Warnings when history has been rewritten.
- Updated review and CI status after branch changes.

Keep local staging, stash, reset, amend and interactive rebase in the CLI and Python API.

Preserve existing Workbench access controls and read-only static demo behavior.

---

## 8. Storage, interfaces and compatibility

### 8.1 Persistent data

Extend the existing SQLite index through versioned, transactional migrations.

| New persistent state | Purpose |
|---|---|
| `reflog` | Reference movement and recovery |
| `branch_upstreams` | Default remote and tracking branch |
| `stashes` | Private workspace snapshots |
| `operations` | Active long-running operations and recovery |
| `operation_steps` | Ordered replay instructions and progress |
| `rewrite_map` | Original-to-replacement snapshot relationships |
| `tag_metadata` | Annotated tag information |
| `gc_retention` | Recovery expiry and abandoned-object tracking |
| `gc_pins` | Active reviews, transfers, runs and workspace dependencies |
| `pending_audit_events` | Reliable publication of reference-change receipts |

Preserve existing BLAKE3 identities, chunk formats, artifact encoding, immutable snapshot serialization and audit chain compatibility.

Do not retroactively modify existing snapshots.

### 8.2 Public interfaces

Implement each core feature through the existing layering.

```text
Talos Rust Core
       ↓
PyO3 NativeRepo
       ↓
Python TalosRepository
       ↓
CLI / FastAPI / Workbench
```

Keep repository semantics in Rust, transport orchestration in the appropriate backend, and presentation logic in the CLI and Workbench.

Provide structured JSON output for new commands, consistent error categories and explicit conflict states.

Extend hosted synchronization through capability negotiation so unsupported operations fail clearly on older servers.

### 8.3 Migration and recovery

- Back up existing SQLite metadata before the first schema upgrade.
- Initialize recovery history from existing references without inventing historical movements.
- Detect legacy interrupted merges.
- Preserve offline repository behavior and optional installation components.
- Ensure temporary server workspaces do not inherit unrelated stashes or operation state.
- Document minimum compatible client versions for upgraded repositories.
- Require upgraded writers for shared storage using the new synchronization guarantees.
- Test backup and restoration with the extended metadata.

---

## 9. Implementation milestones

Each milestone is a separate reviewable delivery with implementation, tests, architecture updates and user-facing documentation.

| Milestone | Deliverable | Dependency |
|---|---|---|
| M0 | `AGENTS.md`, dated plans, future enhancements and architecture schema | None |
| M1 | Quality tooling, source inventory and migration baseline | M0 |
| M2 | Rust repository, SQLite, PyO3 and CLI structural refactoring | M1 |
| M3 | Transactional workspace operations, checkout and hydration safety | M2 |
| M4 | Reflog, safe branch deletion and retention-aware GC | M3 |
| M5 | Safe synchronization across all backends | M3–M4 |
| M6 | Merge cancellation, operation recovery and P0 release | M3–M5 |
| M7 | Workspace diffs, staged diffs, revision expressions and hunk staging | M6 |
| M8 | Restore, reset, removal, movement and historical inspection | M7 |
| M9 | Operation sequencer, revert and stash | M8 |
| M10 | Standalone fetch, lazy synchronization and P1 release | M9 |
| M11 | General text merging and additional merge strategies | M10 |
| M12 | Cherry-pick, amend and provenance-preserving history changes | M11 |
| M13 | Linear and interactive rebase | M12 |
| M14 | Upstream tracking and force-with-lease | M13 |
| M15 | Release tags and remote tag synchronization | M14 |
| M16 | Workbench collaboration features and P2 release | M15 |
| M17 | Remaining repository-wide refactoring and architecture coverage verification | M1–M16 |

Run maintenance batches alongside feature delivery wherever their responsibilities overlap. Cover the remaining frontend, simulation, research, documentation-site and tooling modules progressively throughout the project.

---

## 10. Testing and release criteria

### 10.1 Regression and correctness testing

| Test area | Required scenarios |
|---|---|
| Workspace | Dirty files, untracked collisions, missing chunks, interrupted checkout, lazy artifacts |
| Recovery | Deleted branches, detached HEAD, resets, dropped stashes, expired references |
| GC | Retention expiry, immediate pruning, shared chunks, active PRs, simulation runs, pending operations |
| Remotes | Concurrent writers, stale leases, divergent histories, network interruptions, missing objects |
| Staging | Selected hunks, staged and unstaged changes in the same file, binary rejection |
| Merging | Independent text edits, overlapping edits, YAML keys, binary conflicts, deletion conflicts |
| Rebase | Reordering, squashing, editing, dropping, interruption, cancellation |
| Provenance | Audit verification, original authorship, invalidated gates, unchanged compute accounting |
| Compatibility | Existing repositories, historical codecs, old snapshot IDs, existing CLI and Python consumers |
| Refactoring | Golden fixtures, API compatibility, CLI help, visual regressions and benchmark reproducibility |

### 10.2 Differential testing against Git

Build a test-only comparison harness using disposable Talos and Git repositories.

Execute equivalent workflows and compare observable outcomes for ordinary text repositories:

- Workspace contents.
- Staged and unstaged changes.
- Branch topology.
- Parent relationships.
- Merge outcomes.
- Reset and restore behavior.
- Stash preservation.
- Rebase ordering.
- Reverted changes.
- Rejection of unsafe operations.

Compare semantic results independently of commit hashes and storage representation.

Keep Git out of Talos's runtime dependencies.

### 10.3 CI requirements

Retain existing Rust, Python, frontend, installer, container and Workbench tests.

Add:

- Source length enforcement.
- Architecture schema and symbol validation.
- Comment-policy validation.
- Repository migration tests.
- Crash and concurrency fault-injection tests.
- Multi-backend synchronization contract tests.
- Engineering provenance regression tests.
- Documentation-site build checks.
- Browser tests for new Workbench workflows.
- Compatibility and performance checks for existing mesh codecs.

### 10.4 Definition of done

The project is complete when:

- All P0, P1 and P2 capabilities specified above are available through their intended interfaces.
- Every reproduced safety defect has a passing regression test.
- Existing committed engineering files restore byte-for-byte.
- Historical snapshot IDs and audit receipts remain valid.
- No first-party source file exceeds 600 lines.
- Every source file exceeding 350 lines has a recorded justification.
- Ordinary explanatory comments have been removed and their useful reasoning transferred.
- Architecture YAML accurately describes the implementation and passes CI validation.
- README, CLI reference, handbook and future enhancements are synchronized.
- All existing and newly introduced test suites pass.
- The temporary maintenance baseline is empty.

**The primary release criterion is recoverability.** An engineer must be able to experiment, collaborate, make mistakes and recover their work without compromising model integrity or engineering provenance.

See the [companion plan](2026-12-21-maintainability.md), [mesh codec roadmap](MESH_CODEC_PLAN.md) and [Workbench plan](WORKBENCH_PLAN.md).
