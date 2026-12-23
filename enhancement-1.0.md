# Enhancement 1.0: OpenFOAM mesh history, regional merging and review

**Implementation handoff for Neon · Proposed 2026-12-22 · Talos branch `enhancement-1`**

Baseline inspected: `29294b24c6d2f6d074a0eec4aa433da53da61f23f0519f1eee940016d6296f67`. Recheck the current checkout before implementing. This file is a proposal. Commands, types, tables and routes marked as proposed need implementation. No new runtime behavior ships with this document.

**For Neon:** start with [M0](#14-implementation-sequence). Use [the acceptance matrix](#15-verification-matrix) to decide whether each package is done. The [backlog](docs/FUTURE_ENHANCEMENTS.md) tracks the implementation as **P3-11** and the separate performance study as **P4-16**. Keep the review and regeneration paths available even where automatic merging is disabled.

**The user story:** Two engineers start from the same vehicle mesh. One reshapes the front wing; the other adjusts the rear diffuser. They may edit the same binary file, work on different branches, use different compression anchors, or regenerate meshes from changed inputs. Talos should retain both contributions wherever it can establish correspondence and compatibility, explain uncertainty in engineering terms, and let the engineer review the exact result before publication. Checking out a revision must never replay the intervening commits.

## Reading order

| Section | Decision or deliverable |
|---|---|
| [1. Delivery contract](#1-delivery-contract) | Scope, priorities, invariants, examples and release boundaries |
| [2. Baseline](#2-baseline) | Verified behavior, relevant implementation and traps |
| [3. Architecture](#3-architecture) | Identities, interfaces, data ownership and module boundaries |
| [4. Storage](#4-storage) | Consecutive v1 deltas, checkpoint decisions, layout reuse, sync and GC |
| [5. Mesh discovery](#5-mesh-discovery) | Grouping, common ancestors, provenance and classification |
| [6. Correspondence and regions](#6-correspondence-and-regions) | What “the same place” means, matching and overlap |
| [7. Composition](#7-composition) | Point movement, permutations, local topology replacements, regeneration |
| [8. Validation](#8-validation) | Structural and geometric acceptance, quality, solver integration |
| [9. Decisions and policy](#9-decisions-and-policy) | Automatic merge, Possible Auto-Merge, conflict, regeneration |
| [10. Candidate lifecycle](#10-candidate-lifecycle) | Immutable review, persistence, crash recovery, locking and publication |
| [11. Operation coverage](#11-operation-coverage) | Merge, replay, stash, pull, staging and history |
| [12. Public interfaces](#12-public-interfaces) | Rust, Python, CLI and report contracts |
| [13. Hosted review and Workbench](#13-hosted-review-and-workbench) | HTTP, permissions, PRs, 3D review and interaction states |
| [14. Implementation sequence](#14-implementation-sequence) | Ordered, independently reviewable changes with exit gates |
| [15. Verification matrix](#15-verification-matrix) | Fixtures, assertions, failure injection, corpus and CI |
| [16. Performance handoff](#16-performance-handoff) | Measurements and extension points for the next project |
| [17. Release checklist](#17-release-checklist) | Documentation, compatibility, rollout, rollback and evidence |

## 1. Delivery contract

### 1.1 Decisions already made

1. Support **both directly edited and generated meshes**. Determine how the mesh relates to its inputs separately from determining how its topology changed. Some origins will remain unknown.
2. Treat a `polyMesh` group as **one unit for publication and recovery**. Inside that unit, isolate independent edits and resolve disagreements by region. A whole-side choice is an explicit fallback.
3. Base three-way comparison on the common historical state. Storage anchors can differ across files, clones and branches. Changing the codec must leave correspondence, conflicts, approvals and merged content unchanged.
4. For supported direct edits with proven independence, automatically combine both sides after validation. For interacting edits with a complete, valid solution, expose **Possible Auto-Merge** and require approval by default. No silently averaging coordinates, blending surfaces or dropping edits.
5. Preserve unambiguous edits in a private draft while other regions remain unresolved. The active mesh must never contain a partially assembled result from Talos.
6. A reviewed candidate is immutable. Accept the exact recorded files, modes and deletions. A new candidate invalidates approvals for the old one. Abort and stale-state handling must preserve independent user work.
7. Keep the existing `polymesh-delta-v1` read contract and raw fallback. Consecutive revisions may use the same raw anchor. Make storage decisions using actual deduplicated costs. Keep history immutable.
8. Prioritize correctness and reviewability in this project. Build bounded, measurable interfaces now. The codec and throughput deep dive follows separately.

### 1.2 What counts as delivered

| Scenario | Required user-visible behavior |
|---|---|
| R0 raw, R1/R2/R3 profitable changes | R1–R3 can each reference R0's raw streams directly. Any one restores from its own declared dependencies, even after the R0 snapshot is absent. |
| Two branches move unrelated vertices of the same `points` file, with stable identity | Preserve each selected XYZ triple exactly. Produce one validated mesh and a merge with both parents. No whole-file prompt when policy allows automatic acceptance. |
| Both authors independently make the same change | Include it once. Report it separately from disagreements. |
| Distinct vertices influence the same cell, combined result passes | Present the exact candidate, regions and validation evidence for review. Approval publishes those bytes. |
| Distinct vertices invert a cell together | Block the candidate. Identify the affected cell and edits. No policy override turns this into a valid automatic merge. |
| One conflicting region and 20 independent regions | Keep the 20 independent edits. Resolve only the disagreement, rerun validation, preview and publish the complete result. |
| One side renumbered an otherwise equivalent mesh | Establish a unique, verified mapping or explain the ambiguity. Pure renumbering must never appear as millions of confidently inferred coordinate edits. |
| Two independent local topology replacements with verifiable interfaces | Assemble a reviewable candidate only after all interface, addressing and quality checks pass. Preserve both regions. |
| Both regenerate from changed inputs | Compare the generation recipes, merge compatible inputs, regenerate via an authorized workflow, validate and review. Never silently select an output stale relative to the merged inputs. |
| Origin or mapping cannot be established | State exactly what is unknown. Offer safe whole-side or complete replacement when permitted; retain source snapshots and unresolved decisions. |
| Local, hosted and replay operations | Use the same core decision rules. A paused operation cannot be bypassed by another command or an older UI. |

### 1.3 Release boundaries

- **Required foundation:** flat consecutive deltas, stable representation reuse, grouped conflict protection, durable candidate lifecycle, direct coordinate merging, regional resolution, validation, provenance checks, regeneration handoff, CLI/hosted/Workbench parity and recovery.
- **Required advanced paths with explicit enablement gates:** verified permutations, supported local remesh composition, mixed direct/generated replay and authorized regeneration. Implement and test each separately. Until its gate passes, report a precise reason and use the safe resolution path. A release containing only the foundation must label these limitations and leave the corresponding backlog items open.
- **Outside this project:** rewriting historical snapshots, a new on-disk mesh codec, arbitrary CAD Boolean merging, inventing missing meshing scripts, automatic interpolation of simulation fields, general distributed meshing, automatic blending of incompatible surfaces and a throughput optimization campaign. Record measured limitations for follow-up.
- **Proposed defaults in this document:** conservative approval policy, exact comparisons for content, supported OpenFOAM subset, staged rollout, schema design and command spellings. They are implementation guidance. Preserve the user decisions above if the details change. Document any deviation and its tests.

## 2. Baseline

Start with [AGENTS.md](AGENTS.md) and [docs/ARCHITECTURE.yaml](docs/ARCHITECTURE.yaml). Follow `artifact_ingest`, `checkout`, `replay`, `publication`, `review`, `simulation` and `accelerated_reconstruction` into their subsystem YAML and symbol inventories. See also the [format storage rules](docs/future%20enhancement%20plans/codec/storage.md), [OpenFOAM mesh inspection proposal](docs/future%20enhancement%20plans/codec/cfd/openfoam-mesh.md) and [case discovery proposal](docs/future%20enhancement%20plans/codec/cfd/openfoam-case.md). Those proposals do not establish current capabilities.

Paths beginning `repo/`, `cas/`, `index/`, `objects/`, `mesh/` and `polymesh/` below are relative to `crates/talos-core/src/` unless stated otherwise.

| Current entry point | Verified behavior and implication |
|---|---|
| [`repo/polymesh_delta.rs`](crates/talos-core/src/repo/polymesh_delta.rs), `TalosRepo::prepare_polymesh_layouts`, `prepare_polymesh_dir` | Opt-in directory prepass. Requires all five selected members in HEAD with `RawCdc`, checks locks and files, hashes targets, skips already indexed content, encodes and trial-decodes candidates. Errors currently reach a broad debug-and-skip path. Replace the eligibility restriction and separate real failures from benign fallbacks. |
| `TalosRepo::gainful_polymesh_patch`, `CdcCost` | Prices unique new framed chunks plus canonical per-output layout bytes. The current helper also persists accepted chunks. Separate planning from persistence before comparing multiple candidates. |
| [`cas/layout.rs`](crates/talos-core/src/cas/layout.rs), `LayoutBody::PolyMeshDeltaV1` | A flat list contains raw streams followed by patch chunks. `Points` has one base stream. A topology role has five: `points, faces, owner, neighbour, boundary`. `Layout::referenced_chunks` includes every dependency. |
| [`cas/polymesh_delta.rs`](crates/talos-core/src/cas/polymesh_delta.rs), `PolyMeshDecoder::with_decoded` | Materializes raw chunks directly and verifies hashes. The decoder caches one topology reconstruction and can reuse its base points for identical references. A folder may require a points patch and a topology patch, or several distinct topology reconstructions for mixed layouts. Depth one is a **per-layout** property. |
| [`index/layouts.rs`](crates/talos-core/src/index/layouts.rs), `SqliteIndex::upsert_layout`; [`repo/storage/ingest.rs`](crates/talos-core/src/repo/storage/ingest.rs), `store_ingested_layout` | A content hash has one selected layout in the shared index. An upsert can replace the representation for all paths and snapshots with those bytes. The immutable artifact does not record the layout used at commit time. |
| [`repo/workspace/staging.rs`](crates/talos-core/src/repo/workspace/staging.rs), `stage_paths`, `ingest_and_stage_file` | Per-file fallback can ingest identical bytes as raw. Binary conflict paths reject ordinary `add`. Prepared layouts are rechecked against live bytes. Group resolution requires stronger all-member consistency. |
| [`polymesh/points.rs`](crates/talos-core/src/polymesh/points.rs), `encode_patch`; `polymesh/face_match.rs`, `match_faces`; `polymesh/cell_match.rs`, `match_cells` | Coordinate predictors, reciprocal pairs, canonical face cycles and incident-face matching support lossless compression. Predictors can be wrong and corrected by residuals. They supply candidate correspondences only. |
| [`polymesh/foam.rs`](crates/talos-core/src/polymesh/foam.rs), `Mesh::open`, `points_payload`, `boundary` | The parser checks supported binary framing, incidence and patch ranges. The current patch view keeps name/start/count and discards other entries such as patch type. Additional validation and metadata preservation are required. |
| [`repo/merge/engine.rs`](crates/talos-core/src/repo/merge/engine.rs), `merge_strategy`, `apply_delta`, `finish_merge` | Per-path merge loops over base and incoming keys with equality shortcuts. Ours-only additions can be absent from that union. `finish_merge` checks pending conflicts and commits staging. A grouped check must precede per-file shortcuts. |
| [`repo/merge/conflicts.rs`](crates/talos-core/src/repo/merge/conflicts.rs), `resolve`; [`repo/workspace/transaction.rs`](crates/talos-core/src/repo/workspace/transaction.rs), `Workspace::prepare`, `stage_change` | A side selection can discard local edits. Manual resolution is currently text-only. Do not extend discard semantics to an entire mesh. Use the transaction journal and preflight every affected path. |
| `repo/history/log.rs`, `find_lca`; `repo/merge/{sequencer,graph_rebase,rewrite}.rs`; `repo/workspace/stash.rs` | The LCA helper chooses by distance. Replays use explicit before/after trees. Stash has a separate loop and two saved trees. Graph rebase already guards unstaged tracked edits on continuation. |
| `repo/history/commit.rs`, `commit_staged`, `write_snapshot`; `repo/workspace/tree.rs`, `overlay` | A commit uses the staged overlay. Recheck the approved complete mesh here and at other tree publication paths. `write_snapshot` runs configured validators. An empty validator policy does not validate mesh geometry. |
| `repo/gc.rs`, `gc_workspace_roots`, `gc_expand`; `repo/sync/transfer.rs`, `collect_sync_inventory`; `remote/{push,download}.rs` | Roots include refs, retention, staging, conflicts and pins. Transfers address layouts by content hash. An existing remote key can cause a layout upload to be skipped. Account for pending candidates and alternate local/remote representations. |
| `python/talos_ci/server/{writes,pulls,workspaces}.py` | Branch merge retains scratch on `conflict`; PR merge currently releases scratch in `finally`. Scratch has a copied index with shared CAS and audit. Publication checks the target and imports layouts. Both entry points need the review lifecycle. |
| [`web/src/viewers/review/BranchActions.tsx`](web/src/viewers/review/BranchActions.tsx) | Existing choices are per path; the compare button recognizes STL. Re-fetching a list after a click cannot communicate that a choice affects a whole group. |
| `objects/mod.rs`, `Derivation`; `repo/lineage.rs`; `python/talos_ci/pipeline/runner.py` | Existing receipts can bind inputs, parameters, tool identity and outputs. Check for a receipt that actually covers this mesh. A solver run or a similarly named file is insufficient. |

**Baseline regression witnesses:** `crates/talos-core/tests/polymesh_vcs.rs` currently expects the third revision to be raw and verifies a parentless retained delta after GC. `crates/talos-core/tests/polymesh_vcs/fallback.rs` covers raw fallback, ignore rules, locks and malformed input. Keep the existing oracles, adjusting only behavior deliberately changed. Retain an explicit raw-checkpoint test when changing the third-revision assertion.

## 3. Architecture

### 3.1 Keep these identities separate

| Identity | Meaning | Lifetime |
|---|---|---|
| Snapshot and tree IDs | Historical ancestry, exact file entries, modes and hydration policy | Immutable, retained per existing VCS rules |
| Artifact ID and content hash | Typed file identity and exact original bytes | Preserve historical serialization and lookup |
| Mesh revision digest | Canonical sorted inventory of a logical mesh in one tree | Derived from the group; independent of compression and materialization |
| Merge base | Common historical state used for three-way comparison, or operation-specific before tree | Pinned for the operation |
| Storage anchor | Exact raw streams used to reconstruct one delta | Referenced directly by the selected layout |
| Region ID | Stable identity of an affected connected component in a particular comparison | Scoped to pinned comparison and algorithm version |
| Candidate ID | Digest binding inputs, decisions, validated result and policy | Immutable until retired; approvals refer to this ID |

A merge creates a new logical current state. Taking the incoming mesh can reuse its existing artifact IDs. A synthesized mesh gets new artifacts only for changed content or artifact metadata. The merge snapshot becomes available as the next logical parent immediately. The storage planner decides whether its bytes should be a raw checkpoint. Neither a merge commit nor a branch switch automatically forces raw storage.

### 3.2 Proposed data flow

```text
operation adapter -> pinned base / ours (staged tree) / theirs
                  -> group discovery + generation dependencies
                  -> verified mesh reader -> correspondence -> two change sets
                  -> region analysis -> composition -> private result
                  -> validation -> policy -> ready / review / conflict / regenerate
                  -> immutable candidate + approvals
                  -> recheck inputs -> workspace transaction -> staging / snapshot

verified reader <- existing raw or v1 decoder <- layouts + CAS
result writer   -> storage planner -> codec -> verified layouts + CAS
```

Read and write through repository-owned interfaces. The domain layer receives verified streams, typed values, exact source ranges and explicit evidence. A merge decision must be reproducible from immutable input bytes, declared generation evidence and effective policy with an empty cache. There is no `if encoding == ...` in the semantic merge algorithm.

### 3.3 Proposed modules and interfaces

Use the following as ownership boundaries. Reuse existing types or equivalent names where they fit. Keep cohesive files near 350 physical lines; justify 351–600 in subsystem YAML. Never split by arbitrary line count.

| Proposed owner | Responsibilities |
|---|---|
| `polymesh/revision.rs`, `polymesh/view.rs` | Inventory value types, read-only mesh access, raw framing ranges, typed point/face/cell/patch views. No repository or CLI dependencies. |
| `polymesh/correspondence.rs`, `polymesh/changes.rs`, `polymesh/regions.rs` | Evidence, permutations, change classification, influence sets, connected components and diagnostics. Reuse verified primitives from the existing codecs. |
| `polymesh/compose/{points,topology,interface}.rs` | Deterministic composition and exact file writers. Isolate topology replacement from coordinate-only composition. |
| `polymesh/validation/{structure,geometry,intersections,quality}.rs` | Native checks, metric definitions, uncertainty and failure records. Keep wire integrity checks in existing codecs. |
| `repo/polymesh_delta/{anchor,cost,selection}.rs` | Resolve coherent raw streams, compare grouped plans and persist selected verified layouts. Keep codec transformation in `polymesh/`. |
| `repo/merge/polymesh/{groups,plan,policy,provenance}.rs` | Adapt trees and operations to domain inputs, decide group behavior, evaluate generation dependencies and effective policy. |
| `repo/merge/polymesh/{candidate,resolution,publication}.rs` | Build and validate drafts, bind approvals, enforce locks and atomicity, hand results to the existing workspace/commit engine. |
| `index/mesh_merges.rs`, `repo/gc.rs`, `repo/integrity/` | Durable pending operations, referenced artifacts, migration, reachability, inspection and recovery. |
| `crates/talos-py/src/`, `python/talos_ci/`, `web/src/` | Thin API mappings, user choices, rendering and hosted authorization. Avoid duplicating decision logic. |

Suggested value contracts (pseudocode, not an instruction to introduce a public framework):

```text
MeshMember     = { relative_path, artifact_id, content_hash, size, mode, role }
MeshRevision   = { group_key, inventory[], revision_digest, generation_evidence }
Comparison     = { base, ours, theirs, operation_kind, algorithm_version }
EntityMap      = { domain, forward, inverse, evidence, unmatched, ambiguous }
ChangeSet      = { moves, inserted, deleted, incidence, patches, zones, framing,
                   dependencies, affected_entities, spatial_bounds, diagnostics }
Region         = { id, causes, base_entities, ours_entities, theirs_entities,
                   interface, affected_cells, bounds, resolution_options }
Decision       = { outcome, reason_codes[], checks[], approval_required }
Candidate      = { id, comparison_id, group_results[], output_inventory,
                   resolution_log, validation_digest, policy_digest, format_version }
```

- `MeshRead` should allow block iteration over point triples, face ranges, owner/neighbour pairs, boundary descriptors and exact byte slices. First implementation can materialize verified files to private disk and memory-map them. Expose bounded iterators/ranges; avoid a compulsory three-mesh `Vec<u8>` API.
- `compare(base, side, evidence)` returns deterministic evidence and edits. `compose(base, left, right, choices, sink)` writes a draft and a source map. `validate(draft, context)` returns check results. `decide(evidence, validation, policy)` is pure. `publish(candidate_id, expected_operation)` is the sole route to staging a synthetic group.
- Store large maps as bounded bitsets, sorted ranges or private disk-backed arrays. Distinguish `absent`, `deferred`, `unsupported`, `ambiguous`, `invalid`, `corrupt` and `resource_limit`. A missing promised chunk is different from a deletion.
- Domain functions accept cancellation and progress callbacks with coarse phases. They must give equivalent results for CPU, optional GPU, different thread counts and different layout choices. Validate any acceleration result against the semantic contract.

## 4. Storage

### 4.1 Read contract

```text
R0 raw      R1 Δ(R0)      R2 Δ(R0)      R3 Δ(R0)
                                         |
                                    R4 raw checkpoint
                                         |
                                    R5 Δ(R4)
```

For every accepted v1 layout, its own base descriptors and flat chunk list suffice. No recursive layout resolution, revision scan, patch chain, required cache or dependency on the workspace. A full restore may read several independently encoded members. Preserve `PolyMeshDecoder` verification, sibling reuse and historical readers. `boundary`, zones, sets and other currently raw members retain independent storage.

### 4.2 Resolve a coherent anchor

1. Expand staging targets exactly as today, including tracked ignored paths. Enforce current `codec.polymesh_delta`, explicit raw override, ordinary partial add, lock, file type and supported-format rules. Use the appropriate immutable source tree for synthetic merges. A normal add of selected paths must not silently stage siblings.
2. Capture one stable target inventory. Keep `head_hash`, `target_hash`, `target_size`, `existing_layout`, `mode` and member role separate from any candidate base. Use a private copy or equivalent stable read for mapped inputs; a repository lock cannot freeze external mesher writes. Before publication recheck every dependency, including unchanged siblings and boundary. Concurrent changes cause a retryable failure for that group.
3. Compute `edited = target_hash != head_hash` and `needs_encoding = edited && no_usable_representation`. Classify topology and boundary edits using **edited** even when the changed bytes have a layout. Test for unchanged content relative to the selected base separately. A points-only edit after a remesh must never cause topology recompression solely because HEAD differs from its anchor.
4. A validated `RawCdc` gives one raw stream. For a v1 layout validate role, expected member, layout size/content, stream counts, chunk boundaries, offsets, sizes and absence of trailing references. Split the chunk list by checked `chunk_count`. Only the initial base streams qualify; the patch tail can never become a raw base. Read through verified chunk APIs.
5. Points-only work can use HEAD's raw points or the embedded raw points of its points layout. For a topology edit, prefer the complete five-stream set of a coherent raw HEAD. Otherwise gather distinct **whole** embedded tuples from eligible topology layouts, including their original points and boundary. Do not take whichever topology file sorts first, or splice unrelated points and connectivity with matching counts.
6. A tuple from an old topology layout is only a prediction candidate. Verify it as a complete base mesh, with exact stream hashes and the correct role order. In mixed HEADs, deduplicate candidates by ordered stream identities and use a fixed bounded ordering: complete current raw tuple, then embedded tuples by number of current topology roles sharing them, then lexicographic tuple digest. Default to at most one full topology encode per group in this release. Record skipped alternatives. If no valid tuple exists, use raw or the explicitly costed complete-parent path below.
7. For an optional complete-parent candidate, reconstruct the **exact** parent once into checked scratch, independent of how its members are stored. Chunk raw members privately and charge every missing base chunk to the candidate. The new v1 layout must reference those raw chunks directly. Persist them only if the complete plan wins. This enables recovery from mixed checkpoints without converting unrelated historical rows. Keep this more expensive choice opt-in until the series benchmark justifies automatic use.
8. If a required object or locally promised-as-present chunk is missing/corrupt, propagate integrity or I/O errors. For explicitly deferred data return a structured hydration requirement or choose ordinary raw ingestion from complete local target bytes without touching the deferred base. Never silently repair a corrupt base via fallback. Unsupported targets remain preservable as exact raw files; successful raw ingestion does not certify geometric validity.

### 4.3 Price and persist a group

Refactor `gainful_polymesh_patch` into side-effect-free candidate creation/pricing and a separate persistence step. Keep the existing CPU trial-decode oracle. Model:

```text
new_cost(plan) =
    sum(framed_disk_bytes(chunk) for each unique required chunk absent from store)
  + sum(canonical_json_bytes(layout) for each new distinct layout object)

retained_dependency_bytes(plan) = bytes of the union of all referenced frames
cold_fetch_bytes(plan, client)  = bytes of that union missing on the specified client
```

Use checked sums. Reuse `CdcCost` and the real framing/compression behavior, including early termination only when a comparison is already decided. Count a shared topology patch once, each serialized output layout once, and all charged raw base additions. Report object/index overhead separately if excluded. Existing unverified files do not qualify as free valid dependencies. A plan can save incremental bytes while increasing cold checkout cost.

1. Build the raw alternative over the same changed outputs and the same starting CAS. A previously verified existing representation is normally reused at zero new storage cost. Keep a small per-plan set of proposed chunks; alternatives cannot see each other's speculative writes.
2. Only build a points patch if needed for new points or topology pairing. Only perform reverse pairing for changed topology or when required by the existing validation contract. On topology work, supply the same base coordinates to pairing and topology encoding. Preserve target validity checks for a boundary change alongside points. A boundary-only change remains raw and requires no new topology patch.
3. Evaluate topology as a unit across the outputs that actually require storage. Compare legal whole-group alternatives: all raw, points-only delta plus raw topology, topology delta plus raw points, both deltas. Keep unchanged and reused members intact. Remove combinations that break eligible-base or round-trip checks. Require a strict saving over the all-raw alternative to introduce a delta. For equal-cost winning plans prefer reuse, then fewer distinct dependencies, then more raw members, then lexicographic descriptor identity. Keep mixed results explicit; do not pay an unreported premium for a hypothetical future edit.
4. For accepted patches, independently verify full decoded sizes and target hashes before publishing. Verify all topology decoder outputs, including unchanged siblings produced by a shared patch. Confirm input identities a final time. Persist chunks, then layouts and artifacts, then atomically update index and staging through `TalosRepo::transition`. An error may leave unreachable immutable bytes; it must leave no partial staged mesh or selected layout with missing dependencies.
5. Record why the planner chose `reused`, `points_delta`, `topology_delta`, `raw_initial`, `raw_forced`, `raw_no_gain`, `raw_ineligible`, `raw_no_coherent_anchor` or `raw_deferred_base`. Expose diagnostics without changing historical artifact metadata. Keep no-op adds no-op.

### 4.4 Checkpoints and branch behavior

- First release: allow continuous anchored deltas while the verified grouped plan beats raw. Automatically store raw changed outputs when raw wins. Preserve `talos add --encoding raw-cdc <case>/constant/polyMesh` as the explicit way to materialize a complete supported group as raw, including unchanged members when deliberately requested. Report representation-only changes even when no new commit is required.
- A **complete raw checkpoint** exists only when all five selected members resolve to validated raw streams for that inventory. A mixed result is legal. Label it `mixed`, keep any coherent embedded tuple usable and offer explicit full checkpointing. Never claim every fallback created a new checkpoint. Prove the next changed group can delta again after a full checkpoint.
- Existing behavior selects layouts globally by content. Explicit raw conversion of reused content can affect local copies of old revisions and linked worktrees. Show this scope, verify before switching, respect pins, leave surviving delta dependencies reachable and keep the old snapshot/artifact IDs. Do not claim a remote with a different valid representation was converted. A future branch-local storage preference must be advisory and droppable.
- Never walk all first parents during `add` to infer historic patch cost from mutable layout rows. Reject the earlier `sum(patch_size - minimum)` heuristic: a jump to 60% followed by tiny edits can stay flat, and 5/45/65 and 65/45/5 have equal scores despite opposite directions. Patch payload length also ignores deduplication.
- For later adaptive rotation, record bounded samples by group identity, base tuple and policy version. Test the actual cost of keeping the anchor against creating a checkpoint plus subsequent deltas on the **same** sequence. Include a step change, drift, reversals, flat motion, branches and shallow clones. Until measured gains exist, ship the explicit and raw-wins rules. Missing samples must never change correctness or block offline work.
- A merge taking “theirs” reuses the incoming content; it may encounter a different valid local representation. For synthesized content consider coherent candidates from both parents in deterministic order under the same budget. Retain both historical parents even if the final tree is byte-identical to one.

### 4.5 Same bytes, different representations

Audit normal add, copied cases, restore/re-add, stash, manual ingestion, pipeline inputs, `import_raw_blob`, bundles and hosted scratch publication. For a byte-identical ordinary ingest, reuse a valid available v1 layout before calling the generic raw path. Preserve per-path classification and semantic metadata rules; identical content does not imply the same artifact kind. Reuse must work for an alias that has no HEAD entry. Preserve explicit raw override and documented behavior of other codecs.

On transfer, source and destination may already select different valid layouts for the same content hash. Resolve the destination's selected layout and its required closure. When a remote layout exists, verify its metadata and dependencies before publishing a ref. Retain the local valid complete representation on fetch. If a destination representation is incomplete, hydrate its exact dependencies from an authorized source or fail with actionable details; never combine a layout with the other representation's chunks. For absent keys upload required chunks before the layout, handle racing creators by rereading the winner, then conditionally publish refs. Honor existing lazy promises. Apply equivalent rules in Rust and `python/talos_ci/remote/transfer.py`. Avoid redundant uploads for skipped representations. Do not silently change wire keys, object identities or storage-format versions.

### 4.6 Walkthrough: branches with different checkpoints

Use `B` for the common ancestor, `O` for the target tip, `T` for the incoming tip and `M` for the published merge. In the example each delta annotation describes **points**. All connectivity remains stable. `A0` and `C1` are raw points streams. This is a test scenario, with no assumptions about compression ratios.

```text
                         O1 Δ(A0) ---- O Δ(A0) ----.
A0 raw ---- B Δ(A0) ----<                           >---- M ---- M1
                         C1 raw ------ T Δ(C1) ----'
```

1. Create distinct content for `C1` before forcing its raw layout. Converting the exact same bytes as `B` in this index would also convert the selected `B` representation. Inspect both selected tip layouts immediately before the merge.
2. Restore `B` directly from `A0` and B's own patch, `O` directly from `A0` and O's patch, `T` directly from `C1` and T's patch. The `O1` patch must never be read to reconstruct `O`. A decoder spy should fail on an attempted lookup of the `A0` or `C1` **layout** during these decodes. Raw frame reads by chunk hash are expected.
3. Compare `O` and `T` to `B` even if the stored deltas describe entirely different movements relative to their anchors. A point moved before `B` and unchanged on both branches contributes zero edits. A movement introduced by `C1` and retained in `T` counts on T's side even when T's patch leaves it unchanged.
4. Once the result is validated and fixed, the writer may use `A0`, `C1`, a separately costed raw materialization of a parent, a pre-existing valid representation of the result, or raw `M`. Apply the bounded candidate budget in section 4.2. Do not XOR, add or concatenate the two encoded residuals. No layout may reference a delta as its base.
5. If `M` is raw, a profitable `M1` can directly reference its raw chunks. If `M` is a delta, `M1` can instead share its raw anchor. Merge `M1` with a descendant of `T` and verify the new ancestry calculation accounts for the incoming parent already integrated at `M`.
6. Repeat in a second clone with different selected layouts and with `codec.polymesh_delta` disabled. Check the exact resulting file inventory, edit attribution and policy outcome. Snapshot IDs can differ when authors or timestamps differ.

### 4.7 Reference implementation rules for the storage planner

Factor a single checked stream partitioner out of `Layout::validate_polymesh_delta` or build one over its validated result. `Layout::referenced_chunks` enumerates reachability; it omits stream boundaries and cannot reconstruct a file by itself.

```text
split_v1(layout):
    check layout type, schema, output role, size and base count
    rest = layout.chunks
    streams = []
    for descriptor in [each base in order, patch]:
        require 0 < descriptor.chunk_count <= len(rest)
        refs, rest = split_at(rest, descriptor.chunk_count)
        validate_polymesh_chunks(descriptor.size, refs)
        streams.append((descriptor, refs))
    require rest is empty
    return (streams except last, last stream)
```

Offsets restart at zero for each stream. Preserve repeated hashes, ordering and ranges, even when charging a frame only once. Verify aggregate stream hashes when reading. Use a digest over ordered descriptors **and** chunk references for a physical plan key. Two encodings with equal raw stream hashes can have different chunk boundaries. A `RawCdc` layout must pass explicit size, range and hash checks; the generic validation path does not perform the v1 stream checks on raw layouts.

**Example pricing oracle.** Suppose all base chunks are present. Missing framed chunks cost `a=40`, `b=30`, `c=50`, `d=20`, `e=10` units. One new points layout costs 3 and one new topology output layout costs 5, in either encoding for this toy example. Raw points require `{a,b}`, raw topology `{b,c}`, points patch `{d}`, topology patch `{d,e}`. The four totals are:

| Points | Topology | Unique missing chunks | Layout charge | Total |
|---|---|---|---:|---:|
| Raw | Raw | `a,b,c` | 8 | 128 |
| Delta | Raw | `b,c,d` | 8 | 108 |
| Raw | Delta | `a,b,d,e` | 8 | 108 |
| Delta | Delta | `d,e` | 8 | 38 |

If all delta choices require the same extra 90 units of newly materialized raw base chunks, the best delta now ties raw at 128. Choose raw. Repeat with two additional topology outputs, charging their distinct serialized layout objects and sharing the patch. Use real `serialize_canonical` lengths for integration tests. A partial raw-cost cutoff is valid only for the plan it bounds: never reuse the truncated set to price a different union.

**Storage exit gate:** raw and delta forms yield the same artifact IDs for the same typed content and metadata. Historical decoder tests pass unchanged. Copy/re-add does not replace a selected delta. Each retained delta restores from its own layout and the frames identified by `Layout::referenced_chunks`, with no ancestor objects. Verify GC, fsck, bundles, eager/lazy/shallow transfer, explicit overrides and linked worktrees with both push orders.

## 5. Mesh discovery

### 5.1 Construct the comparison

Use `B` for the historical base, `O` for ours and `T` for theirs. Resolve and pin original IDs, source ref when named, target ref or detached HEAD, ordered parents, operation mode, stage overlay and generation dependencies. For a normal non-fast-forward merge, `O` begins as the clean current tree. Replay has a different definition; see section 11.

For semantic merges, require one unambiguous best common ancestor. Compute common ancestors and remove those that are ancestors of another common ancestor. The existing distance-based `find_lca` tie-break alone cannot establish this property. If more than one remains, proceed only if their relevant mesh and dependency inventories are identical, record all candidates and choose a deterministic representative. Otherwise pause with `ambiguous_merge_base`. Preserve existing non-mesh behavior. No common ancestor plus two different additions means add/add conflict. Do not substitute empty trees for missing promised parents; require deepening when ancestry is uncertain.

### 5.2 Discover logical groups before file shortcuts

1. Walk the sorted union of **all three** path maps, including ours-only additions, deletions, modes and staged additions. Match a normalized path component equal to `polyMesh`. Avoid substring matches such as `polyMeshBackup`. Confirm OpenFOAM role names and headers before semantic composition. Recognize partially missing/deleted groups from either other tree.
2. Include all descendant entries in the inventory, including `sets/`, `cellZones`, `faceZones`, `pointZones`, addressing files and unknown members. Preserve bytes for unchanged ancillary files. Track file type and executable mode. Never follow a symlink to read a mesh. Treat unsupported modes, case collisions, overlapping groups or path/file transitions conservatively.
3. Key by repository-relative case root, region, mesh instance/time and partition. Keep independent cases separate. Account for `constant/polyMesh`, `constant/<region>/polyMesh`, numeric times, moving meshes with time-specific `points` over earlier connectivity and decomposed `processor*` groups. A direct `polyMesh/` inventory can be reviewed without a full case.
4. For time-dependent data resolve each required role against the same pinned snapshot and proper region, following OpenFOAM's applicable instance rules. Record the actual source paths. Shared earlier topology makes affected time instances dependent. If the resolver cannot establish the relationship, block automatic combination across those instances. Never synthesize missing `faces` in a points-only time directory just to make the codec eligible.
5. Treat coupled regions, cyclic/AMI/processor patches, decomposition addressing and affected partitions as a joint validation boundary. In the first supported subset, conflicting edits touching these dependencies require explicit resolution or regeneration of the coupled set. Distinct directories can share an interface. Do not auto-merge partitions separately and claim global validation.
6. Detect an exact whole-group relocation from a unique matching inventory; preserve the move and map other edits only if paths, case references and dependencies can be mapped uniquely. Split, duplicate, ambiguous move, rename/rename and delete/modify cases stop for review. Include removed paths in lock and abort sets.
7. Derive an inventory digest from canonical versioned encoding of sorted relative paths, roles, exact content hashes, sizes and modes with unambiguous lengths. Keep location and dependency linkage in the comparison key. Compare hydration separately: a lazy flag change cannot create a geometry conflict. Preserve a legitimate mode change or report a mode conflict. Never equate missing local bytes with deletion.

For each group perform the following **after** grouping and dependency discovery. These shortcuts select content; always check generation consistency before publication.

```text
O == T                       -> keep once
O == B                       -> select T, including additions and deletions
T == B                       -> select O
both deleted                 -> delete as one unit
one deleted, other changed   -> group conflict
both added differently       -> group conflict unless a verified common origin exists
both changed differently     -> classify and compare
```

Mark every consumed group path so the ordinary per-file loop cannot touch it again. Leave unrelated text, YAML, JSON, custom drivers and other binary behavior alone. If semantic composition is disabled or unavailable, **keep the grouping protection**.

### 5.3 Classify two independent dimensions

| Dimension | Values and evidence |
|---|---|
| How the mesh is managed | `direct`: trusted project declaration or explicit operator evidence that the mesh is authoritative. `generated`: verified output inventory tied to generation inputs/tool receipt. `hybrid`: generator output followed by recorded direct edits. `unknown`: insufficient or inconsistent evidence. |
| What changed from B | `identical`, `metadata_only`, `point_motion`, `permutation`, `local_topology`, `global_remesh`, `unsupported`, `ambiguous`. Determine separately for O and T from the actual files. |

Generation can preserve connectivity. A direct operation can renumber every entity. Equal counts, timestamps, the existence of `snappyHexMeshDict`, or a high nearest-neighbor match rate cannot prove origin. Keep unknown explicit. For an imported mesh, allow a trusted maintainer to declare the mesh authoritative for specified case paths. Bind the declaration to the effective policy and record it. Never let incoming branch content silently opt itself into weaker checks.

For generated groups identify source geometry, mesh dictionaries, included files, units/transforms, mesher version and digest, flags, refinement parameters, random seed where applicable, partition recipe and output member hashes. Prefer an existing `Derivation` whose recorded outputs cover the complete inventory. If the worker currently produces only simulation outputs, add a separately recorded mesh-generation stage. Preserve existing stage keys for unchanged behavior. A recipe digest must include resolved input bytes and tool identity. Missing required includes, unknown tool identity or unknown environment inputs make the recipe incomplete.

Compare the **proposed merged inputs** against the inputs recorded for the chosen output, including when only one branch edited `polyMesh` or neither did. If a known dependency changed without an equivalent valid output, flag `stale_generated_mesh`. Avoid unrelated solver-only changes invalidating geometry unless the declared recipe consumes them. For ambiguous external files, explain the missing linkage and allow explicit replacement or declaration through policy.

### 5.4 First supported format and evidence requirements

Keep the storage reader, semantic reader and writer capabilities separately testable. The initial target below follows [`polymesh/foam.rs`](crates/talos-core/src/polymesh/foam.rs), [`foam/incidence.rs`](crates/talos-core/src/polymesh/foam/incidence.rs) and [`foam/validation.rs`](crates/talos-core/src/polymesh/foam/validation.rs). Add stricter semantic checks in the new reader without tightening historical decoding or raw preservation.

| Member | Initial semantic subset | Additional proof for synthesis |
|---|---|---|
| `points` | Binary `vectorField` or `pointField`, little-endian 64-bit scalars. Counted list of 24-byte XYZ records. | Keep framing as exact byte ranges. Check count × 24, payload end and trailing framing. Never skip whitespace-looking bytes inside a binary payload. |
| `faces` | Binary `faceCompactList`, signed 32-bit labels. Offset list followed by vertex indices. | For F faces require F+1 offsets, first zero, monotonic spans of at least three labels, final offset equal to label count. Check every label and every loop. |
| `owner` | Binary `labelList` or `labelIOList` of F cell labels. | Valid dense cell domain and consistent optional `nCells` notes. Verify face order relative to the cells. |
| `neighbour` | Same label classes. Either I internal entries, or F entries with `−1` at every boundary face. | Preserve supported padding convention. Never convert padding to a real cell index. A topology rewrite must regenerate count notes and padding consistently. |
| `boundary` | `polyBoundaryMesh`, ASCII dictionary entries even where header format is `binary`. | I is the first patch start or F with no patches. Require unique patch names, contiguous ranges through F, known type and fully interpreted coupling-relevant metadata. Preserve unmodified raw slices including comments. |
| Zones, sets and ancillary files | Unchanged bytes may be retained when labels keep their meaning and dependencies are understood. | Any changed addressing requires an explicit type-aware remap or regenerated replacement. Handle unknown dependency semantics conservatively. |

For the first writer require a consistent `LSB;label=32;scalar=64` architecture for the binary payloads, or a separately verified equivalent dialect profile. The existing header reader permits absent fields; do not treat omission as independent proof of the machine format. Reject inconsistent declarations, duplicate authoritative keys, unsupported directives, truncated payloads and size overflows. Start with one undecomposed, static, uncoupled region and explicitly supported ordinary patches such as `wall` and `patch`. Keep additional dialects and cases available for grouped resolution. Historical bytes in any format remain checkout-capable under the original reader rules.

Use a read result that reports **independent** capabilities, for example `restore_bytes`, `inspect_topology`, `prove_stable_labels`, `write_point_motion`, `remap_addressing`, `validate_geometry`, `run_recipe`. Each unavailable capability carries a reason. A mesh may qualify for inspection but have no safe writer. A `checkMesh` pass cannot establish the identity of a moved label.

### 5.5 Generation evidence that survives another clone

Use existing [`Derivation`](crates/talos-core/src/objects/mod.rs) objects for actual stage executions. Use a distinct versioned mesh-generation stage, with outputs keyed by canonical member paths. Keep generator output separate from the result of an intentional later manual edit. A generated state needs a link to exact output bytes; an ordinary direct edit needs a trusted intent declaration or a review of the remaining uncertainty.

1. **Declare scope.** A trusted repository policy maps case/region to management mode and, where applicable, an approved stage profile. Give each tracked mesh one unambiguous owner. Reject overlapping conflicting declarations. For imports, bind an explicit declaration to the inventory and actor. Treat a future declaration change as a policy change. Store only portable case paths and profile identities in shared evidence.
2. **Resolve inputs.** Expand declared inputs and supported includes against the pinned tree. Record a sorted path → artifact ID map. Include implicit defaults, resolved parameter values, units, executable/image digest, distribution/version, seed and relevant parallel execution settings. Refuse path escapes, include cycles and unknown dynamic expansion. A missing optional include and a newly present include must produce different input evidence. Keep private machine configuration and credentials outside the recipe.
3. **Compute a recipe identity.** Use `Derivation::compute_key(stage, inputs, params, solver_digest)` for the new stage. Its v1 key omits `profile` as a separate argument. Put every output-affecting profile value and the mesh recipe schema version in canonical `params`. A changed worker implementation must change the tool digest or versioned stage. Preserve the old algorithm and existing stage keys.
4. **Verify the receipt directly.** Read the exact immutable derivation ID attached to the snapshot and validate that its key, inputs, solver identity, output IDs, member paths, artifact sizes and content hashes match this case. `TalosRepo::snapshot_derivations` currently skips unreadable objects for display; implement a strict evidence path. A referenced but corrupt receipt is an integrity error. Lack of any applicable receipt is `unknown`, unless policy requires one.
5. **Distinguish cache hits from historical executions.** The baseline `derivations.derivation_key` is unique and `SqliteIndex::upsert_derivation` uses `INSERT OR REPLACE`. Two executions of one recipe can have different outputs. Resolve historical evidence by immutable object ID, never solely by the currently indexed cache winner. Preserve both reachable receipts and their artifact edges. Rebuild derived edges or add a versioned receipt index if necessary. A nondeterministic key must not return an arbitrary cached output as authoritative.
6. **Carry evidence forward.** On normal publication pass the verified output's derivation ID into the existing `Snapshot.derivations` path. The current automatic merge passes an empty list; change that intentionally. Retain an existing generation receipt only if its bound inputs and outputs still match. Do not copy solver gate summaries to a changed tree. Referencing a historical execution must not call `record_derivation` as a new run. For hybrid work retain the raw generated precursor and explicitly identify the result as edited, with its own evidence; never describe the generated precursor's receipt as producing different bytes.
7. **Support later edits and transfers.** Carry forward still-valid mesh evidence on unrelated commits, squash, replay and hosted publication. If no direct receipt reference exists, a bounded lookup may recover an exact prior match; otherwise preserve uncertainty. `collect_sync_inventory` currently makes derivation input/output chunks eager. Measure and document this consequence for large groups. Do not silently weaken transfer or GC closure to improve lazy-clone numbers. Verify a fresh clone can distinguish generated output from edited output with no local review database.

The generator's availability affects whether Talos can run it now. A machine without the generator can still check an existing complete receipt and the corresponding bytes. A tool identity missing from the receipt has a different meaning: the recipe cannot be verified.

## 6. Correspondence and regions

### 6.1 Establish identity before measuring movement

Compute `B → O` and `B → T` separately. Express changes in B's entity space. Keep the direction of all maps explicit; existing pairing files may run target-to-base. Reject out-of-range values, duplicate claims, missing inverse mappings, overflow and accidental sentinel use.

**Path A: stable labels.** Require the supported format and point count; verify equal indexed face membership, winding, owner/neighbour incidence, patch assignments, region identity, compatible boundary types and dependent addressing. The simplest fast proof uses byte-identical topology, boundary and relevant ancillary files. If only framing differs, prove parsed equivalence and retain a separate metadata edit. Compare XYZ triples by original bits per label. Explicitly check for inconsistent units, coordinate frames, global transforms or evidence that labels were repurposed. A direct label-preserving edit must keep the same point identity even when another vertex lies closer.

**Path B: verified permutation.** Enable only after the stable-label suite passes:

1. Support a trusted explicit permutation tied to the source and destination digests, or derive candidate pairs from exact coordinates and unique structural landmarks. Reciprocal nearest pairs can narrow a search. They cannot decide a move.
2. Require a one-to-one, onto point mapping for a pure permutation. For motion plus renumbering, require unambiguous evidence for moved points from stable IDs or uniquely anchored incidence. An arbitrary distance cutoff or the first acceptable graph match is insufficient.
3. Map polygon loops to base labels. Verify complete cycles, rotation, orientation, incidence and consistent owner/neighbour orientation changes. Build inverse face and cell maps. Verify every cell's incident faces, boundary patch membership and dependent zone/set addressing, including oriented face-zone flags.
4. Detect repeated geometry, symmetry, indistinguishable landmarks and multiple valid permutations. Reject unresolved automorphisms. A 360-degree periodic grid rotated by nearly one sector can give a unique nearest match for every vertex and still shift the logical labels by one. Tests must defeat this case.
5. Prove round-trip maps for all affected metadata. Preserve an explicitly selected output ordering; favor an unchanged target ordering when possible. Resolve incompatible requested orderings as metadata choices. Record mapping evidence and identity of the output order. Never silently invalidate cached external addressing.

**Path C: changed topology.** Identify intact, uniquely corresponding exterior cells first. Classify remaining components as possible local replacements only if the cut separating changed and intact cells can be proven identical on both sides. Otherwise classify global/ambiguous and follow section 7. Unmatched entities are evidence of change, not automatically safe additions.

### 6.2 Compute exact changes and influence

For a stable-label points file:

```text
for each base label p, compare the complete 3 x 64-bit coordinate record:
    if O[p] == T[p]: use O[p]; classify unchanged or identical_edit
    else if O[p] == B[p]: use T[p]; classify theirs_only
    else if T[p] == B[p]: use O[p]; classify ours_only
    else: retain (B[p], O[p], T[p]); classify divergent_edit
```

XYZ is one edit. Do not take X from one author and Y from the other. Preserve signed zero and any selected source bits exactly. Non-finite coordinates are invalid for geometric composition. Differences smaller than a visualization tolerance remain exact edits. Never round, snap or discard them automatically.

Compute each side's **direct edits** and **influence** separately:

1. Direct edits include positions, insertions, removals, face membership or winding, connectivity, cell membership, patch definitions, boundary ranges, zones, sets, addressing and framing.
2. Expand changed vertices to incident faces, face owners and internal neighbours. Expand topology changes to removed/added cells and cut faces. Include adjacent cells used by quality calculations and any explicitly coupled partner. Record which rule added each dependency.
3. Bound affected geometry in base and final positions, including moved faces and cells. Use a spatial broad phase to identify potential intersections with other edits **and unchanged geometry**. Confirm candidate contacts with precise tests. Two disconnected surfaces can intersect despite sharing no indices.
4. Create a graph joining edits that share an affected entity, a coupled dependency, a verified geometric interaction or an unresolved interface. Derive connected components in deterministic base-entity order. Do not create a single region just because distant faces share a patch name. A change to the patch definition itself can affect all its members.
5. Distinguish identical edits, independent exclusive edits, interacting noncontradictory edits and divergent edits. Shared influence increases the review requirement; direct disagreement needs a decision. Track geometry changed on both sides identically once, including its influence on any remaining changes.
6. Assign each region a digest over comparison ID, method version, sorted entity kinds/IDs, interface IDs and relevant source member digests. Use stable source-local IDs for additions. Human labels such as `Rear diffuser • region 2` are presentation only. Never infer a semantic part name without a source patch, zone or declared mapping.

For large meshes, scan once to mark touched label sets, gather incidence in bounded batches and use disk-backed sorted runs where necessary. Store large region memberships separately from the summary. A region count is not a vertex count. Report counts so `ours_changed = ours_only + identical + divergent`, `theirs_changed = theirs_only + identical + divergent` and `unique_changed = ours_only + theirs_only + identical + divergent`. Interacting cells are a separate metric.

### 6.3 Reference algorithm for independent regions

Use this as a correctness oracle before optimizing. `support` is the set of entity and dependency keys read by an edit's affected checks. A `write` is a proposed change to an entity value. Sharing a support cell and writing different values to one point have different consequences.

```text
make one edit node for each unique edited entity and attribute
attach both side values to the same node if both wrote that attribute
mark an exact agreement as a single agreed contribution
for each edit node in stable order:
    emit (dependency_kind, dependency_id, edit_id) for every support item
sort emitted triples by dependency, then edit_id
for each dependency run:
    union its first node with each remaining node
    record evidence for cross-side interactions
for each spatial candidate pair:
    check actual contact and permitted adjacency
    attach confirmed interactions or uncertainty to affected nodes
assemble connected components; canonicalize by sorted member identities
```

- In the first stable-label implementation, stream point records to write a side-selection bitmap and a sparse table of divergent triples. Scan compact face offsets and labels to find touched faces. Map each touched face to owner and real neighbour. For neighbour-dependent metrics, make a second incidence pass to include the cells actually read by the metric. Avoid storing one heap allocation per vertex.
- A high-degree cell with `k` edits needs `k−1` union operations, not all pairs. Keep counts and representative witnesses, with exact memberships accessible on demand. When memory is limited, spill sorted triples to private runs. Bound the run count and merge fan-in. For a spatial index use complete bounds on supported primitives, query every changed primitive against the full relevant geometry and deduplicate pairs by canonical ID.
- An agreed node contributes its selected value to both comparisons. The agreed node by itself is never a disagreement. If it connects two otherwise exclusive contributions, include the connection in the review evidence. If two changes are exclusive to the same branch, their adjacency alone does not require a cross-branch review.
- When unresolved alternatives affect bounds, use the union of all alternatives for conservative discovery. Keep a candidate incomplete until choices are explicit. Rebuild affected support and perform final validation on the actual selected geometry. If conflicts appear only after assembly, report them against the responsible nodes and keep unaffected selections.
- Produce one compact attribution table indexed by base identity and source-local identity for additions. Record selected side, reason, resolved scope and output entity. For an explicit whole-side choice, enumerate omitted contributions in the audit summary. A count of successfully written records cannot reveal a swap between two labels.

**Worked case:** O moves points `{8, 90, 120}`, T moves `{90, 120, 401}`. Both write the same bytes at 90, different bytes at 120, and the supports of the four labels are disjoint. The result has one ours-only point, one theirs-only point, one agreement and one disagreement. The initial draft already selects O[8], the shared value at 90 and T[401]. Choosing T in the disputed region selects T[120] only. Verify all four records plus an exact hash of the remaining unchanged ranges. If 8 and 401 instead affect a common cell, retain both and report a separate interaction for validation and review.

## 7. Composition

### 7.1 Coordinate edits

1. Select a verified output order and exact framing. Merge independent changes to prefix/suffix, comments and header bytes only when one source or both agree and the parsed role/architecture remains valid. Preserve unchanged bytes. Conflicting framing requires an explicit choice. Handle an incompatible precision or label width as unsupported.
2. Stream complete triples into a private output, retaining their origin: B, O, T or explicit resolution. Reuse untouched member artifact IDs. For unresolved labels retain alternatives in the draft, with a visible unresolved marker in metadata only. No conflict marker bytes may enter a binary file.
3. Generate per-region choices: keep O's disputed edits, keep T's, restore B where present, or supply an explicit complete replacement. Keeping one region's side must leave every unrelated chosen record untouched. For interactions that require discarding more edits, enumerate the loss and require confirmation. A whole-group choice is separate.
4. Recompute affected dependencies, collisions and validation after a choice. A change can join previously distinct regions. Invalidate affected choices when their inputs change; preserve unaffected ones only after proof of unchanged identity. Assign the resulting draft a new ID.
5. Emit final inventory, re-open it with the independent reader, verify all selected bytes and run section 8. Do not publish before acceptance. For the coordinate-only path, verify topology, boundary, zones and sets are still the intended originals.

### 7.2 Local topology replacements

Treat topology composition as a separate feature with its own fixtures and policy flag. The initial supported case is two interior replacements inside a single region with invariant, conforming interfaces. For each side:

1. Find the maximal proven unchanged exterior. Build the changed cell component and a surrounding ring of mapped intact cells. Determine its base cut faces, side cut faces, interface vertices and orientation relative to the exterior. Record the removed cells and every new interior entity.
2. Verify the same closed cut on B and the side: bijective interface vertices with exact positions, matching ordered face cycles, opposite orientation when viewed from opposite cells, identical incidence to the intact exterior and no holes, duplicate faces, dangling edges, hanging nodes or unsupported coupling. Prove that unchanged exterior cell geometry and references agree. Treat a shifted seam as a new interaction.
3. Require the two replacements to remove disjoint base cells and retain independent support rings. Test each replacement against the other and against retained geometry. Fail closed on overlapping or uncertain volumes. A disjoint pair of bounding boxes helps reject interactions; it does not prove the mesh is valid.
4. Assemble a fresh logical mesh. Keep untouched exterior entities once. Remove declared interiors and insert new interiors in deterministic order by region and source-local ID. Map seam vertices and faces exactly once. Rebuild dense point/face/cell labels, face offsets, owner/neighbour arrays and winding consistently. Preserve internal-face ordering constraints, contiguous boundary patch ranges and original supported numeric widths.
5. Remap all affected zone/set entries, addressing and orientation flags. Require an explicit mapping for split/merged labels or a validated regenerated dependent artifact. Unknown label-bearing files, nonuniform fields, changed exterior patches or decomposed interfaces block this path until supported. Never leave a field silently aligned to the wrong cells.
6. Verify exterior equivalence, replacement membership and the union of both authors' changes against the source maps. Round-trip the emitted files, validate the complete candidate and require review for this initial feature. If any proof fails, retain both original regions; offer regeneration or a complete user resolution.

**Mixed direct edit and local remesh:** replay a direct XYZ selection only when a unique exact mapping exists from every edited entity into the remeshed exterior, all coupled dependencies remain valid, and the edit's influence avoids the replacement and its seam. Validate and require review. If the target entity disappeared or changed meaning, prompt for an explicit reapplication on the new mesh.

### 7.3 Generated and hybrid meshes

```text
merge declared source inputs -> materialize pinned recipe in private workspace
                              -> authorized meshing step or user-provided output
                              -> capture exact output inventory and generation receipt
                              -> safely reapply mapped direct edits if any
                              -> validate -> review -> publish
```

- Merge compatible source inputs through existing drivers. Keep independent changes to geometry and meshing parameters where their own formats permit. A conflicting CAD file, dictionary expression or unresolved include must be resolved first. Never treat opaque binary CAD as automatically composable.
- If one existing output exactly covers the merged recipe and there are no lost direct edits, reuse that output. If both outputs claim the same recipe but differ, retain both identities, report nondeterminism and require review. Never assume regeneration reproduces an earlier byte sequence.
- Use a declared, authorized mesh-only job from the optional OpenFOAM plugin. The existing `talos_openfoam.aero_openfoam.run_openfoam_docker` couples meshing, `checkMesh` and solving; extract a supported meshing/validation path without accidentally running the solver. Keep worker behavior/versioning explicit. The core installation must work without Python solver packages, Docker, OpenFOAM or a GPU.
- Do not execute an `Allrun`, arbitrary repository script, new extension or uploaded command during merge discovery, preview or acceptance. Use the host's existing approved worker, image, permission, quota, cancellation and isolation controls. Bind the job to the input digest and operation generation; discard a late result from a superseded operation. Record actual execution and cache reuse correctly.
- Without an authorized runner, return `regeneration_required`, list merged inputs and provide a safe export/import workflow. Admit a complete user-generated replacement from an explicit source directory or isolated upload. Validate its exact inventory, distinguish attested output from a trusted tool receipt and respect project policy. Never infer successful validation from `talos add` succeeding.
- For a hybrid mesh, preserve separately recorded direct modifications. Regenerate the base output, then try the mixed mapping rule above. If the raw generated predecessor is unavailable, explain that the direct delta cannot be isolated. Never erase the manual changes silently.
- Invalidate stale simulation outputs, gates and cached claims by their actual dependency graph. Preserve historical receipts and compute accounting. Do not delete tracked result files automatically. Flag obsolete fields/outputs and require appropriate remapping or regeneration before a project declares the result simulation-ready.

### 7.4 Worked generated case: two engineers both reran the mesher

Suppose the tracked geometry is split into `case/constant/triSurface/front.stl` and `case/constant/triSurface/rear.stl`. The recipe also consumes `case/system/blockMeshDict`, `case/system/snappyHexMeshDict`, a refinement include and a pinned generator. Symbols below stand for exact immutable identities.

| Tree | Front | Rear | Settings | Recipe | Output |
|---|---|---|---|---|---|
| B | F0 | R0 | S0 | K0 | H0 |
| O | F1 | R0 | S0 | KO | HO |
| T | F0 | R1 | S1 | KT | HT |
| Proposed merged inputs | F1 | R1 | S1 | KM | Unknown until matched or generated |

1. Build a private merged input tree. The one-sided front change comes from O. The rear and settings changes come from T. Confirm S1 still references F1 and R1 in compatible units and the correct frame. Removing the front surface from S1 is a real interaction even when no individual file conflicts.
2. Show the two independent source changes in the review. If the new mesh is globally renumbered, report counts and any verifiable exterior correspondences separately. Never assign a confident per-cell origin to the rest. A spatially local source edit can change layers, refinement or partitioning throughout the mesh.
3. Recompute KM from the merged input closure. When KM differs from both KO and KT, neither HO nor HT is a valid generated result for KM. A resolution taking HO wholesale must either restore its corresponding inputs with explicit loss disclosure or intentionally change the management policy; it cannot leave falsely current generation evidence.
4. If a verifiable prior execution of KM exists, check its entire output inventory and use it under the project's reuse rules. Otherwise show `regeneration_required`, the changed input list, the approved job profile, required resources and any unresolved references. Permit the operator to export these exact inputs and a manifest for offline generation. Recompute the manifest at import and reject mismatched operation or recipe identity.
5. On success, register HM privately, check both regions' source dependencies, rerun required validation and present HM for review. Record exactly which source changes survived, which portions of HM have verified label correspondence and any unresolved hybrid edits. An approval refers to HM. Acceptance must never run KM again.
6. If both edits live in one binary geometry file and no trusted driver can merge it, pause on that geometry file. Preserve any independently merged settings and both original meshes. A choice to supply replacement geometry invalidates KM and all outputs bound to it.

**Dictionary handling.** OpenFOAM dictionaries can include other files, repeated keys, conditionals and substitutions. For the first release, allow unambiguous whole-file equality/one-sided selections and verified disjoint changes to supported literal dictionary keys. For a typed driver, attach each edit to its dictionary path and key, preserve comments and order by splicing original token ranges, and reparse the complete merged dictionary. Treat ordered lists as units unless a schema defines a stable element key. Resolve includes in their correct case context. Reject unresolved substitutions, duplicate effective keys, order-dependent overlays and incompatible units. Never evaluate embedded code during comparison. If the typed driver is absent, a successful generic text merge still needs explicit verification of the effective generation inputs before running a job.

**Externally generated meshes without receipts.** Run structural and regional comparison to retain useful evidence. If a trusted operator establishes stable entity identity or a conforming exterior, the appropriate direct/hybrid rules can produce a reviewable proposal where policy permits. If two independent remeshes have no common mapped exterior and no reproducible inputs, the files alone cannot tell Talos which final geometry both authors intended. Show both structures and sources, preserve any verified independent work, and require an explicit complete result. Do not label a manual import as a reproducible generation.

## 8. Validation

There are three independent questions: can Talos restore the bytes, is the composed mesh valid under the supported model, and does the result satisfy project engineering requirements? Keep separate records for each. A correct hash or successful trial decode answers only the first.

### 8.1 Mandatory native checks for synthesized meshes

| Check | Required evidence |
|---|---|
| Input and output framing | Role, class, architecture, supported byte order, precision, label width, declared count, checked lengths and offsets, exact payload/suffix, file sizes and hashes. Reject malformed lengths before allocation. |
| Coordinates and faces | Finite triples, in-range distinct labels, usable polygon arity, no zero-area or self-crossing faces, valid winding. Preserve source bits outside authored changes. |
| Incidence | Owner count equals face count. Neighbour entries match internal faces or supported padding. Dense valid cell labels, distinct owner/neighbour, consistent face orientation and correct internal/boundary classification. |
| Closure | For each cell, oriented face loops form a closed surface with paired edge uses and no unsupported non-manifold connectivity. Verify connected shell and edge incidence; reject duplicate face use. |
| Volume and inversion | Calculate signed volume from consistently oriented face triangles relative to a local origin with stable summation. Check positive volume, orientation and local degeneracy. Positive aggregate volume alone cannot rule out folded cells. |
| Patch and addressing | Patch names, types, ranges and complete boundary coverage. Check zone/set indices, face-zone flips, required coupled metadata and any remapped references. Unknown affected semantics block synthesis. |
| Spatial compatibility | Broad-phase acceleration over changed geometry versus changed and unchanged geometry. Narrow-phase robust intersection and containment tests; allow only expected shared entities and declared contacts. Include seam and exterior tests for topology edits. |
| Preservation | Confirm every unaffected entity came from the expected source and every resolved change is reflected in the output. Verify file inventory including added/deleted members and modes. |

Define supported shapes and numeric predicates before enabling native acceptance. Start with consistently oriented closed polyhedra whose faces and cells the validator can certify. Use a stable triangulation for supported faces; a naive vertex fan on a concave or warped face can fabricate intersections or volume. For unsupported shapes return `inconclusive` with evidence. Reuse vetted geometric predicates with compatible licensing and CPU availability. Document scale-sensitive error bounds in project units; near-zero, ambiguous signs or unstable results need an exact fallback or an inconclusive result. Never choose a global epsilon that equates distinct authored coordinates. Cross-machine disagreement must force review or rejection, never a weaker automatic result.

### 8.2 Quality and external gates

- Record minimum signed volume, minimum face area, maximum skewness and non-orthogonality where supported, worst entity IDs and changes relative to B/O/T. Define units, formula versions, sample scope and thresholds. Quality limits come from trusted project policy; do not silently adopt a solver preset for unrelated cases.
- Where configured, run `checkMesh` on the **already composed candidate** in an isolated temporary case. Reuse the plugin's `openfoam_metrics.parse_checkmesh_output` and `CheckMeshMetrics.quality_violations` only after hardening missing-metric handling. The current parser can default absent numeric fields to zero. Require expected metrics, successful completion, recognized output and relevant topology/geometry checks. Missing output, timeout or unavailable required validator means `inconclusive`.
- Treat external validation and regeneration as separate operations. The validator must not remesh. Verify candidate digests before and after external execution. Store the engine/version, policy, command profile, covered regions, diagnostics and report digest. Exclude volatile timestamps and logs from deterministic geometry calculations.
- Run full validation on every synthesized output for initial delivery. A future incremental validator must prove equivalent coverage including unchanged neighbours and remote collisions. Cached evidence is reusable only for identical input digests, validator versions, policy and coverage.
- Keep supported pre-existing whole-side selections and arbitrary raw history restorable. Report unsupported geometry honestly. A project may require validation even for selecting an existing side. Unsupported content may be kept by an explicit authorized whole-side decision under ordinary binary policy; it cannot be presented as a validated synthetic merge.

Each check returns `pass`, `fail`, `inconclusive` or `not_applicable` with a reason, scope and optional entity IDs. A mandatory `fail` blocks the result. A missing mandatory proof cannot be approved away. `not_applicable` requires a rule establishing why it is inapplicable.

### 8.3 First geometry implementation and its limits

Start with a testable geometric domain: finite coordinates, conforming closed cells, planar simple convex faces, strictly positive cell volumes and a common unit/frame. Expand support for non-convex or warped shapes only with a validated decomposition and comparison fixtures. A valid OpenFOAM mesh can fall outside this subset. Distinguish that outcome from a proven invalid mesh.

1. Build oriented cell loops from stored face order: outward for the owner, reversed for the neighbour. Check each directed edge has exactly one opposite use within that cell. Check connectivity of the face graph and local vertex links. Reject multiple shells, repeated boundaries or unrecognized baffles for this profile.
2. For each face find a non-collinear triple, prove coplanarity under the selected predicate contract, project by dropping the largest normal component and check simplicity and orientation in the projected polygon. Verify nonzero area and consistent convex turn direction before a deterministic fan triangulation. Keep the triangle-to-face map. Do not silently reorder a bad loop until it looks valid.
3. For a convex cell, certify the interior side of each outward face plane for all non-face vertices, with a strictly interior reference point. A local degeneracy or ambiguous orientation needs a witness or an inconclusive result. For oriented face triangles `(a,b,c)` and interior point `q`, accumulate `dot(a−q, cross(b−q, c−q)) / 6`. Require consistent signs, a positive stable sum and agreement with an independent test oracle. Translation of the entire case by a large offset must not silently change acceptance.
4. Build conservative bounding boxes. For this convex profile, a narrow-phase separating-axis test can reject disjoint cell pairs using face normals from each cell and nonzero cross products of their edges. Robustly classify positive-volume overlap, separation and contact. Where projected intervals only touch, establish the contact set is contained in the permitted shared face, edge or vertex with the correct identities. Never skip every pair sharing one vertex. Fail on containment, extra contact or coincident unconnected shells unless a dedicated contact model proves them legal.
5. Run geometry checks on B, O, T and the final candidate as applicable. Attribute a pre-existing defect to its input and a new defect to the composition. Do not convert a validator's inability to certify an input into a claim that the input is invalid. Compare the final state by default. A swept-path collision requirement for a moving simulation needs explicit time steps or a separately declared motion model; conservative swept bounds alone cannot prove a collision occurred.
6. For each failed check return a reproducible witness: check/version, case and group, entity IDs in output and input spaces, actual and expected values or bounds, coordinate units, responsible regions, and the smallest useful geometry for preview. Put large witness lists in bounded evidence files. Distinguish total failed checks from displayed examples.

**Quality definitions:** compute cell and face centroids from the chosen verified decomposition. For an internal face with oriented area vector `S` and centre-to-centre vector `d` from owner to neighbour, define the geometric non-orthogonality measure in degrees using `atan2(norm(cross(S,d)), dot(S,d))`. Reject undefined directions. A skewness metric must state the reference intersection, normalization length and boundary convention. Do not alias a Talos metric to a similarly named OpenFOAM gate until its formula, tested distributions and tolerance agree. If exact solver parity is required, use the pinned solver's report for that gate.

## 9. Decisions and policy

### 9.1 Four semantic outcomes

| Outcome | Conditions | Next action |
|---|---|---|
| `auto_merged` | Supported identity, independent edits or exact agreement, no unresolved dependencies, mandatory checks pass and effective policy permits | Apply the verified result through the operation's normal transaction. For a paused operation report it as ready until the entire operation can finish. |
| `possible_auto_merge` | Complete, validated candidate, no contradictory decisions outstanding; interacting influence, elevated risk or policy demands review | Show candidate and evidence. Require explicit approval of that ID. |
| `conflict` | Divergent edits, ambiguous identity, invalid composition, unsupported interacting operations or unresolved metadata | Preserve independent edits privately. List regions, causes, options and any blocked checks. |
| `regeneration_required` | Known generated source mismatch, remesh without safe correspondence, or dependent outputs need rebuilding | Resolve inputs, run an approved recipe or supply a complete replacement. |

Operational failures such as a corrupt chunk, disk exhaustion, stale tip, permission denial or required hydration are errors or blockers with actionable codes, not successful semantic classifications. Never label an invalid result “Possible Auto-Merge”. A valid candidate may still require engineering judgment.

Decision order: check pinned inputs and permissions → detect stale generation dependencies → classify identity and direct disagreements → compose compatible edit sets → validate → apply policy. Preserve all simultaneous blockers. The overall operation cannot finish while **any** group or ordinary file is unresolved. Report counts per group and preserve the individual outcomes; for a summary show conflict before regeneration, review, then ready. Recompute only after the relevant blocker changes and issue a new candidate ID.

### 9.2 Proposed repository configuration

```toml
[merge.mesh]
auto_merge = "independent"
overlapping_regions = "review"
require_validation = true
allow_local_remesh = false
require_check_mesh = false
unknown_origin = "review"
```

- `auto_merge`: `off` preserves grouped manual resolution; `review` requires approval for every new synthetic result; `independent` allows proven disjoint direct changes. During rollout use the conservative `review` mode until the release gates pass; document the effective default per release.
- `overlapping_regions`: `review` by default; `validated` explicitly permits interacting but noncontradictory stable-label point edits when all proofs pass and branch rules allow. This permission does not cover ambiguous mappings, topology reconstruction, regeneration or explicit conflicts.
- `require_validation` is always true for automatic or synthesized candidates. Reject unsafe combinations in configuration; a flag cannot bypass mandatory checks. `require_check_mesh` adds a project-specific external gate.
- `allow_local_remesh` enables supported, proven replacements after the advanced tests pass. Initial topology composition always requires review. `unknown_origin = "review"` permits a validated proposal only with stable correspondence and no known stale dependencies. `block` requires an explicit authoritative declaration or provenance first.
- Store and validate settings in `repo/config.rs` and its get/set/unset paths. Reject unknown enum values and unsafe combinations. Expose effective values and policy origin. Keep `codec.polymesh_delta` separate. Merging raw meshes must work with that codec disabled.
- Mandatory safety rules take precedence, then hosted branch protection and project gates, then trusted repository policy, then stricter user preferences. Incoming files, a copied scratch config, a CLI flag and an admin override cannot weaken these checks. Recompute the effective policy at acceptance. A change invalidates prior approval.

### 9.3 Worked decision examples

| B → O | B → T | Expected result |
|---|---|---|
| Move front wing | Move rear diffuser, separate influence | Auto-merge if direct and valid |
| Move vertex 31 to X | Move vertex 31 to the exact same X | Take once |
| Move vertex 31 along X | Move vertex 31 along Y | Conflict on the complete triple |
| Move one corner of a cell | Move another corner; result valid | Possible Auto-Merge |
| Move one corner of a cell | Move another; result inverted | Conflict with cell evidence |
| Move disconnected shell | Move second shell into first | Conflict despite zero shared vertex IDs |
| Renumber points | Edit mapped vertex | Review if mapping is proven; otherwise conflict |
| Change geometry and remesh | Change meshing dictionary elsewhere | Regenerate with combined inputs if output is stale |
| Edit a zone | Renumber its cells | Remap with proof or pause; no unchecked concatenation |
| Change compression anchor only | Edit geometry | Select the geometry change; no storage conflict |

### 9.4 Planner order and stop conditions

The following is the proposed control flow for a divergent merge or replay step. Work on private inventories. Preserve the normal fast-forward path for an already authored revision; enforce any existing required publication checks there.

```text
pin the operation's inputs and establish the before tree
discover all groups, dependent groups and possible source inputs
plan ordinary paths once, excluding consumed mesh paths
form proposed dependency inventories from ordinary results
for each jointly dependent set of groups in stable order:
    if evidence is corrupt or data is unavailable:
        record operational blocker with exact dependency; continue
    if relevant source paths have unresolved choices:
        preserve known edits; pause on the source choices; continue
    if generated evidence no longer covers merged inputs:
        preserve source plan and direct edits; request regeneration; continue
    if exact whole-group equality or one-sided selection applies:
        check dependency consistency and selection policy; record choice; continue
    if semantic synthesis is disabled:
        record grouped manual choices; continue
    compute evidence for B→O and B→T; classify each transformation
    retain independent selections and record unresolved decisions
    if any required decision or correspondence remains open:
        persist draft and blockers; continue
    compose all supported contributions exactly once
    independently read and validate the complete result
    if any mandatory check failed or is inconclusive:
        retain evidence and alternatives; forbid acceptance; continue
    create immutable candidate; classify policy as ready or review
if any operation, group or file still blocks:
    persist the enclosing pause even if there are zero per-file conflicts
else:
    recheck and publish through the owning operation
```

Treat a source input that is itself another generated output in dependency order. Collapse coupled groups into a single validation set. Cyclic generation recipes need an explicit joint producer or a blocker. If a newly resolved ordinary path adds an include or changes group ownership, rediscover affected dependencies before using an old decision. An unchanged mesh can still depend on a changed input outside its directory.

## 10. Candidate lifecycle

### 10.1 Persistent state

Use one repository-owned state machine for the CLI, replay and hosted operations. Preserve the existing merge and sequencer state for their current responsibilities. Add a versioned descriptor for mesh work and a durable operation generation. Do not serialize millions of vertex IDs into `MERGE_STATE`, conflict rows or a browser response.

```text
idle -> analyzing -> ready -----------------------------> staged -> finished
                  -> needs_resolution -> composing -----> validating
                  -> needs_regeneration -> composing ---> validating
validating -> needs_resolution | needs_regeneration | needs_review | ready
needs_review -> approved -> ready
any pending state -> stale | blocked | aborting
stale -> explicit reanalysis or abort
blocked -> retry after remediation or abort
aborting -> restored -> idle
```

`ready` means the group may be applied. Only the enclosing operation can publish a branch. Keep the selection, approval and final publication distinct even when a single CLI command completes all three. All mutation requests carry an operation ID, expected generation and, where applicable, candidate or draft ID. Reject stale requests and repeated conflicting choices. Identical retries return the recorded state without double publication.

**Proposed local index design:** the baseline uses schema v3. Introduce the next available version, expected v4, with tested backups. Choose shared tables explicitly keyed by worktree ID instead of silently inheriting worktree-zero state. Keep the example names if available; reconcile with intervening migrations. This design protects old writers from unknowingly opening an index with pending mesh decisions.

| Proposed table | Key and required data |
|---|---|
| `mesh_operations` | `(workspace_id, operation_id)`, unique active operation per workspace; kind, phase, generation, actor, target ref/expected ID, source ref/expected ID or pinned revision, before/after tree IDs, merge base evidence, original HEAD/stage/deferred-state digest, enclosing operation cursor, policy digest, timestamps |
| `mesh_groups` | `(workspace_id, operation_id, group_key)`; B/O/T inventory digests, classification, dependencies, active draft/candidate IDs, decision, reasons and counts |
| `mesh_candidates` | immutable descriptor keyed by candidate digest, scoped to workspace/operation, format version, semantic result inventory, validation report digest, evidence references, parent draft ID and creation generation |
| `mesh_decisions` | append-only generation, group/region, action, candidate or draft ID, actor, evidence and approval scope; changes supersede earlier decisions |
| `mesh_roots` | workspace, operation, root kind and object identity for retained snapshots, artifacts, derivations and any additional immutable dependencies |

Use enforced keys and uniqueness, checked versions, bounded payloads and transactions consistent with existing SQLite conventions. Add a transition test proving a copied hosted scratch index does not inherit the source workspace's unrelated pending operations. Scope linked worktree registration, removal and cleanup explicitly. For large evidence, store immutable side files under a private per-workspace directory such as `.talos/mesh-merges/<operation-id>/`, with checked relative names, length and digest in the descriptor. Write, sync and atomically publish new side files before referencing them. After DB commit clean only proven-unreferenced side files. A crash may leave orphans; a live descriptor must never refer to temporary or unverified content.

Migration: follow `index/schema.rs` immediate lock and re-read convention. Make a restorable `.pre-v4.bak` for existing indexes including WAL state; preserve earlier backups. The baseline writes `user_version` inside its `version < 3` block. Move the final write after all applicable migration bodies so an existing v3 index is actually advanced. Hold the transaction through schema verification; roll back on error. Test fresh creation, v0–v3 upgrade, linked worktrees, migration interruption, unsupported versions and reopening backup with the previous binary. Update read-only schema inspection and backup/restore utilities. Do not bump historical snapshot, layout, artifact or audit formats incidentally. Distinguish local index compatibility from a v1-capable client's ability to read a published mesh.

### 10.2 What the user approves

Create a canonical descriptor with domain/version separation and stable ordering. Use existing repository canonical serialization and content hash utilities. Include:

- Repository/worktree operation identity, kind, comparison generation, B/O/T digests, ordered source snapshot IDs and original ref expectations. For a named source, retain its ref as well as its resolved ID; for an explicit detached ID check only that immutable source.
- Group and dependency inventories; mapping proof, algorithm version, region membership digests, decisions, generation recipe and evidence; trusted policy and required validation profiles.
- Exact sorted **result** entries with path, artifact ID, content hash, size, mode, hydration and explicit deletion records. Bind the final proposed tree or an exact staged-overlay digest for all source inputs that affect this mesh. Include the expected output ordering and metadata choices.
- Mandatory check results, coverage and immutable validation receipt digests. Keep wall time, progress, transient absolute paths, render caches and later approvals outside the identity. Store large evidence by verified content reference.

`candidate_id = hash(canonical_descriptor)`. Do not include the candidate's own ID inside the hashed descriptor. An approval is a separate record bound to the candidate, required role, operation generation and actor. Fixed-length full IDs are the machine contract. UI labels may abbreviate after checking uniqueness.

A **draft** has unresolved alternatives and no acceptance capability. A **candidate** is complete and validated. A preview is a rendering derived from either one. Never promote the preview mesh or overwrite the approved result by rerunning the mesher. Identical semantic output under another codec has the same mesh bytes; physical chunk choices, mutable layout IDs and GPU execution are excluded from semantic decision identity.

For an operation with multiple groups, an approval covers only the exact listed candidates. Use a sorted batch digest if providing “accept all”. Do not approve a new group implicitly. An unrelated README resolution may coexist with an approved mesh if it is outside the bound dependency scope. Changing mesh inputs, dependent metadata, source or target heads, policy, mandatory validator versions or a chosen region requires reanalysis and fresh approval.

Keep **two counters** distinct. `operation_generation` is a monotonically increasing concurrency token. Every successful mutation advances it, including approving one of several groups. `comparison_generation` belongs to a group and changes when that group's comparison, choices, dependencies or evidence change. A request must name the current operation generation. An approval binds the candidate and its comparison generation, and records the operation generation at which it was granted. Approving a second unchanged group cannot retroactively invalidate the first approval.

| Event | Retain | Invalidate or block |
|---|---|---|
| Preview cache eviction or selection of another fully verified layout | Candidate and approvals | Regenerate only derived display data where needed. |
| Repeated request with identical request ID and payload | Previously recorded response and resulting generation | Reject reuse of the request ID with a different actor or payload. |
| Region choice changes | Proven independent selections outside the affected component | Previous candidate and approval for the affected group and dependants. |
| Required validator profile changes | Original input comparison and old report for inspection | Produce fresh evidence, candidate ID and approval before publication. |
| Unrelated file resolved | Candidates whose dependency inventories remain identical | Recheck overall tree gates when the complete tree is ready. |
| Named source or target changes, disappears or switches workspace | Old candidate for export and inspection | Mark stale. Require an explicit restart against the new tips. |
| Independent local edit appears while a review is pending | Reviewed bytes in private storage and the user's live edit | Block overwrite. Offer deliberate adoption or export and reconciliation. |

### 10.3 Transaction and concurrency protocol

1. **Capture:** under the repository writer guard verify idle/clean requirements, acquire the operation slot, record the enclosing state and current generation, validate paths, capture the exact three input trees and pin roots. Preserve the original overlay, per-path hydration, sparse rules and materialization state needed for abort. Include paths added by later manual resolution in the abort inventory.
2. **Analyze:** release long-held write transactions only after durable registration and pinning. Read immutable data into private scratch. If an existing entry point currently holds `TalosRepo::transition` for the entire call, introduce explicit capture/prepare/finalize phases. Avoid nested writer locks. Never keep a SQLite transaction open during human review, network access, meshing or a solver job. Other operations must observe the pending state.
3. **Persist:** under the guard re-read operation generation, input refs, stage/dependency digests and locks. Publish candidate artifacts and layout dependencies using the repository store. Bind roots and state atomically; verify the actual inventory before exposing review. Keep unaccepted mesh edits out of the active workspace. Ordinary unrelated file conflicts may still use the existing merge workflow.
4. **Review:** serve immutable candidate data and concise summaries. A resolution creates a new generation. Never mutate an approved descriptor. Support cancellation between batches; preserve the last complete state. Do not confuse a failed analysis with a completed empty change set.
5. **Recheck:** before applying a result, verify role and branch rules, both named refs, workspace ownership, locks on every touched/deleted path, generation, candidate digest, evidence, layout closure, exact bytes and materialized local fingerprints. Detect new user edits since analysis. Reject stale state and preserve the draft for inspection. No automatic rebase behind the reviewer's back.
6. **Prepare:** use `Workspace::prepare` and existing path collision, mode and journal machinery for the entire group. Preserve sparse/excluded and lazy entries without treating absence as deletion. Use `discard=false` except for explicitly verified operation-owned changes with recorded before/after fingerprints. Refuse untracked collisions, unsafe links, unapproved overwrites and changed file types before touching originals.
7. **Apply:** prepare all group files and deletions, then call `Workspace::apply` within the enclosing transition. Atomically update staging rows, stats, conflicts, operation progress and the enclosing state. Verify staged inventory equals the candidate manifest. If the operation commits, use existing `commit_staged`/`write_snapshot` and ref/audit paths. Preserve parent order `[ours, theirs]` for a normal merge and operation-specific semantics elsewhere.
8. **Finalize:** release roots only after durable publication, a safe transfer to normal staging roots or complete abort. Flush existing pending audit receipts idempotently. Delete private files after commit. On a retry identify a previously published result via operation receipt and expected ref, avoiding duplicate history, CI jobs, audit events or compute charges.

The existing transition journal and `workspace_commit` marker coordinate SQLite and filesystem recovery. If adding control files, register them in `repo/workspace/transaction.rs` recovery state or keep authoritative state in the transaction. Test interruption before and after every boundary. Atomicity here means recoverable all-or-nothing repository publication; arbitrary external programs can observe a sequence of filesystem operations. Keep solvers out of an active transition and run validation in private scratch.

### 10.4 Guards, abort and retention

- Expose grouped blockers to `status` and every commit path. A clean file-level conflict table cannot authorize an unapproved candidate. Guard direct `commit`, `merge --continue`, squash completion, `amend`, replay rewrites, hosted direct scratch commits and any alternate tree publication paths. Verify the staged group and bound generation inputs **again** at finalization.
- Ordinary `add`, partial staging, hunk staging, unstage, restore, checkout, reset, rm/mv and stash must not clear or split pending mesh groups. Block only operations that violate the pending-state contract. Continue to allow resolution of unrelated conflicts and explicitly authorized input edits. Source edits invalidate affected candidates.
- If someone regenerates in place, `--ours`, `--theirs` and abort must preserve those edits. Offer explicit whole-group adoption after showing the inventory and taking a verified private snapshot. Reject an incomplete, unstable or ambiguous inventory. Require acknowledgement of untracked additions and deletions. Never ingest ignored scratch output or delete unrelated untracked content as a side effect.
- Abort removes only operation-owned changes and restores original tracked bytes, modes, staged entries, sparse/lazy state, refs and cursors. Check current bytes against recorded operation fingerprints first. On independent edits pause with exact paths and recovery/export instructions; retain verified backups. Never use a broad forced restore over user changes.
- Resume after restart from durable generation and matching scratch evidence. A missing optional preview can be rebuilt. A missing candidate object, modified proof or corrupt mandatory evidence blocks acceptance. Export diagnostics or explicitly restart; never create a different candidate under the same ID.
- Extend `gc_workspace_roots`, `gc_reachability`, `gc_expand`, fsck, scratch pins and repository backup. Include pending data from every registered workspace, both source snapshots, candidate artifacts, blobs used only by evidence and any relevant derivations. Traverse result artifacts through current valid layouts and `referenced_chunks`. Fail closed if pending metadata cannot be parsed. Respect existing hosted/scratch and sequencer GC exclusions. Check `gc --dry-run` and actual pruning.
- Pending decisions are private workspace state. Do not push them with ordinary history. A completed merge must be independently restorable with no private files. Record an auditable summary of inputs, outcome, per-region choices, approver, candidate and validation identities, plus actual generation receipts. Use the established audit mechanism and recovery convention; keep existing signatures and historical audit entries intact.

### 10.5 Specific integration traps and recovery oracles

| Baseline behavior | Required change and negative test |
|---|---|
| `TalosRepo::require_idle` looks for `MERGE_HEAD`, `MERGE_STATE` and `SEQUENCER`. | Consult the active mesh-operation row as well. Crash after capture and before any marker file. Reopen and refuse a competing checkout while permitting recovery. |
| `apply_delta` returns paths and a vector of conflicts; several callers only pause on a nonempty vector. | Return an internal result with an explicit pending flag/operation ID. Update merge, linear and graph replay and hosted projections. Test an unchanged `polyMesh` with an unresolved generated-input dependency and **zero** file conflicts. |
| `finish_merge` checks `MERGE_HEAD` against the recorded incoming ID. | A branch can move while `MERGE_HEAD` stays identical. Re-resolve a named branch on acceptance in the authoritative index. Test source-only movement. Never reset a moved ref to its old value during abort. |
| `Workspace::stage_change` checks local content against working stats; a missing file has no current fingerprint. | Also compare the captured inventory of present/absent/deferred entries and original modes. A new deletion, chmod or type change must block overwrite even if bytes still match or the path is absent. Check locks even for sparse paths that need no filesystem write. |
| `Workspace::apply` rechecks the journal's before-images. | Prepare one combined change set for a transition. Do not apply ordinary changes and then replay the same journal to apply mesh changes. Inject a concurrent rewrite between preflight and the first rename; rollback must preserve that rewrite. |
| `commit_staged` constructs a tree by overlaying changes on HEAD. | Compare the resulting full group to the manifest, including unchanged members, plus all newly covered paths. Comparing only changed staging rows misses deletions and extra files. Repeat the guard for `write_snapshot` and rewrite callers with operation-specific proof. |
| Hosted `initialize_workspace` currently materializes files using `read_snapshot_file` and `write_bytes`; `publish_snapshot` compares artifact IDs. | Use mode-aware, bounded file materialization; include mode-only edits and removals in the lock set. An executable mode change with identical bytes must survive publication and respect locks. |

**Recovery sequence:** first let existing workspace recovery finish or roll back the journal; then read the operation and publication receipt in a consistent transaction. If committed, reconcile only outstanding cleanup and notifications. If paused, verify pins and immutable evidence before offering actions. If a worker died without a committed result, fence that job generation, retain the last complete draft and offer retry. If state disagrees with refs or evidence, surface a read-only recovery report and keep roots. Never infer completion from an absent scratch file or an empty conflict table.

## 11. Operation coverage

Factor a single planner over explicit trees. Adapters supply their own ancestry and publication rules. Do not reopen `HEAD` inside the domain planner to infer them.

| Operation | B / O / T or equivalent | Required behavior |
|---|---|---|
| Normal merge, `--no-ff` | Best common base / current staged view / incoming tip | Group before shortcuts. Two parents on success. Preserve exact incoming identity even when all mesh content comes from ours. |
| Fast-forward, `--ff-only` | Existing ancestry check | Reuse exact target tree, existing validator, lock and hydration semantics. No synthetic mesh, no needless re-encode. Refuse divergence with ff-only. |
| Squash | Same comparison as merge | Same approval and validation. Stage the result without adding a second parent. Preserve current CLI versus hosted squash-commit behavior. |
| `pull --merge` | Fetched tracking tip as incoming | Retain tracking ref identity when invoking merge from `python/talos_ci/remote/sync.py`; propagate pause and report. Never claim a completed pull on a pending review. |
| Cherry-pick | Chosen parent / current staged view / picked commit | Respect mainline and `--no-commit`. Show actual revision labels alongside ours/theirs. Persist cursor and decisions on pause. |
| Revert | Reverted commit / current staged view / selected parent | Apply the inverse changes through the same planner. Preserve unrelated later edits. |
| Linear rebase, edit, squash, fixup | Original before and after / current rewritten state | Guard continuation against unstaged group edits and pending approvals. Keep authorship and invalidate stale gates/derivations on changed trees. |
| Graph-preserving rebase | For an original merge, each old parent → mapped parent applied to its authored result | Use the stored per-parent cursor. Never recompute an unrelated merge base. Revalidate previously composed regions when the next parent changes dependencies. Preserve ordered rewritten parents. |
| Stash apply/pop | Stash base / current clean state / saved worktree, plus separately saved index when requested | Analyze both saved trees before changing either. Preserve distinction between working and staged results. If a review is needed, leave workspace and stash intact and report blockers or enter a recoverable review. Drop a popped stash only after complete success. |
| Hosted branch merge and PR merge | Pinned target and source, policy from authoritative repository | Reuse the Rust planner and pending workflow. Preserve PR approvals, branch protection, actor and job ownership. |
| Direct restore, checkout, download and clone | Exact selected revision | Never run a geometric merge to reconstruct stored history. Preserve existing selected-file behavior outside a pending operation. |

For `stash apply --index`, compute `W = merge(stash_base, current, saved_workspace)` and `I = merge(stash_base, current, saved_index)` separately for each affected group. Validate both. Write W to the workspace and stage the difference from current to I. Without `--index`, leave staging as required by the current stash command. If the author staged edit A, then added unstaged edit B, and the current branch gained disjoint edit C, expect `{A,B,C}` in the worktree and `{A,C}` in the restored index. If B actually reverted A, expect `{C}` in the worktree and `{A,C}` in that index. Never replace the index with the original stash entries over C.

Respect `--skip` only for sequencers that support it. Graph rebase currently supports continue and abort. First dispose of the current step's mesh state safely, then advance or restore according to existing semantics. Legacy pending states without group metadata require a compatibility path. Never reinterpret an old per-file approval as approval of an entire group. Reconstruct safe grouping from pinned B/O/T when possible; otherwise allow a protected abort and fresh retry.

## 12. Public interfaces

### 12.1 Core and bindings

- Keep `TalosRepo::merge_strategy`, `resolve`, `finish_merge`, the current `MergeReport` and `ConflictRecord` contract available. Adding a required field to a public Rust struct can break downstream literals. Introduce a richer versioned report and request methods or additive wrappers, then project to the legacy contract.
- Proposed native methods: `plan_mesh_merge`, `pending_mesh_merge`, `mesh_merge_region`, `resolve_mesh_region`, `adopt_mesh_result`, `accept_mesh_candidate`, `revalidate_mesh_candidate`. Reuse the enclosing operation's continuation and abort. Do not require implementation callers to sequence low-level file operations correctly.
- For old callers, a pending mesh action remains a blocking `status="conflict"` with compatible `binary:mesh.openfoam` records for differing paths. A v2 envelope adds `mesh_merge`, action codes and phase. When group evidence alone blocks (for example stale inputs and unchanged mesh), expose a real group blocker, never manufacture a fake tracked path. Legacy clients must be unable to clear the requirement with file-level resolution.
- Bind via `crates/talos-py/src/{recovery,workspace,workspace_history}.rs` or a cohesive new module, `NativeRepo` helpers and `python/talos_ci/{vcs,references,changes}.py`. Use owned JSON/byte buffers, typed errors and lazy optional dependencies. Add schema fixtures and Python tests for new and legacy reports. Avoid returning complete mesh arrays through PyO3 JSON.

### 12.2 Proposed CLI

Preserve current invocation and strategy flags. The following are target interfaces:

```bash
talos merge aero/rear-wing
talos merge --preview
talos merge --preview --json
talos merge --accept-auto
talos merge --accept-auto --candidate "$CANDIDATE_ID"
talos resolve case/constant/polyMesh --region "$REGION_ID" --ours
talos resolve case/constant/polyMesh --region "$REGION_ID" --theirs
talos resolve case/constant/polyMesh --region "$REGION_ID" --base
talos resolve case/constant/polyMesh --ours --whole-mesh
talos resolve case/constant/polyMesh --theirs --whole-mesh
talos merge --export-inputs "$EMPTY_CASE_DIR" --group case/constant/polyMesh
talos merge --regenerate --group case/constant/polyMesh --recipe "$RECIPE_ID"
talos resolve case/constant/polyMesh --from-dir "$RESOLVED_MESH"
talos resolve case/constant/polyMesh --manual
talos merge --continue
talos merge --abort
```

- `merge --preview` reads the current pending proposal, lists groups and reasons, and displays the current candidate ID. Reading a preview must not start a job, hydrate silently, modify staging or create a replacement candidate. Provide an explicit request for missing data. If adding preflight before merge, use a distinct `--dry-run <rev>` mode with no durable operation.
- `--accept-auto` approves and applies only a current `possible_auto_merge` candidate. Interactive use with one candidate shows its identity and summary and requires confirmation. Noninteractive use requires the full expected ID. For multiple candidates require a specific ID or a confirmed batch digest. If this resolves the last blocker, finish the normal merge through its guarded continuation; otherwise report remaining work. For replay and stash use their owning command's continuation rules. Explain whether the result was staged or committed.
- Region choices affect only disputed edits in that region. For a grouped path, a bare file-level `--ours`/`--theirs` must explain the full scope and require an explicit group or region choice before replacing unrelated edits. `--whole-mesh` previews losses, deletions and mode changes. Preserve original choices for ordinary single-file conflicts.
- `--manual` on a group adopts the complete in-place inventory after preflight and validation. `--from-dir` imports a separate directory without destroying either input. Competing choices, region plus whole-group flags, an invalid path or stale region fail without side effects. Support explicit validated deletion when the selected side deletes the group.
- `--export-inputs` requires a resolved input inventory and a fresh empty destination outside the repository and scratch paths. Write a portable manifest beside the exported case with operation, group, generation, recipe, input hashes and expected output roles. `--regenerate` starts only an approved profile matching the expected recipe; show resource and compute implications before dispatch. The separate generated directory can return via `--from-dir`. For offline transfer, verify the manifest against the current operation, verify all supplied output hashes independently and apply the declared trust policy. The manifest alone cannot attest which tool produced the result.
- `--continue` refuses missing decisions, stale inputs or a changed approved inventory. `--abort` works before and after approval until final publication. Provide corresponding inspection and resolution commands for pending replay steps. `status` includes the next valid command and operation kind.
- Human output: success `0`, pending decision `1`, invalid combinations `2`; retain existing error handling for I/O and validation. Preserve existing `--json` compatibility including its exit convention. Expose `pending`, `outcome`, `next_actions` and `published_snapshot` explicitly so automation never infers successful publication from a zero exit or an empty conflict array.

Example pending review, with illustrative counts:

```text
Possible auto-merge • case/constant/polyMesh
  Source: aero/rear-wing     Target: main
  Candidate: 9aad…           Policy: review interacting edits
  Points changed: ours 28,412; theirs 21,625; identical 37
  Unique changed: 50,000; divergent: 0; interacting regions: 2
  Connectivity unchanged; geometry and required quality checks passed
  Region 1: rear wing mount — shared cells
  Region 2: endplate — adjacent quality checks
  No mesh files have been replaced.
  Review: talos merge --preview
  Accept: talos merge --accept-auto
  Cancel: talos merge --abort
```

Example v2 JSON shape, shortened IDs for readability only:

```json
{
  "schema_version": 2,
  "status": "conflict",
  "snapshot_id": null,
  "pending": true,
  "published_snapshot": null,
  "merged_paths": [],
  "conflicts": [
    {"path": "case/constant/polyMesh/points", "kind": "binary:mesh.openfoam",
     "base_artifact_id": "b…", "ours_artifact_id": "o…", "theirs_artifact_id": "t…"}
  ],
  "mesh_merge": {
    "operation_id": "op…",
    "generation": 4,
    "phase": "needs_review",
    "base": "b…", "ours": "o…", "theirs": "t…",
    "policy_digest": "p…",
    "groups": [{
      "path": "case/constant/polyMesh",
      "origin": "direct",
      "change_kinds": ["point_motion", "point_motion"],
      "identity": "stable_labels",
      "outcome": "possible_auto_merge",
      "reason_codes": ["shared_cell_influence"],
      "candidate_id": "9aad…",
      "counts": {"ours_only": 28375, "theirs_only": 21588, "identical": 37, "divergent": 0},
      "region_count": 2,
      "validation": {"mandatory": "pass", "report_digest": "v…"},
      "next_actions": ["preview", "accept_auto", "abort"]
    }]
  }
}
```

Define stable reason codes with tests for at least `same_vertex_different_value`, `shared_cell_influence`, `ambiguous_correspondence`, `ambiguous_merge_base`, `topology_changed`, `interface_mismatch`, `unknown_addressing`, `unsupported_format`, `unknown_origin`, `stale_generated_mesh`, `missing_recipe`, `inverted_cell`, `intersection`, `quality_failed`, `validation_inconclusive`, `hydrate_required`, `stale_candidate`, `local_edits`, `path_locked`, `resource_limit` and `integrity_error`. Include human remediation, precise affected paths and optional entity references. Never expose private server filesystem paths.

## 13. Hosted review and Workbench

### 13.1 HTTP and publication

Use existing `/api/repos/{repo}` routes and add versioned fields or subroutes. Keep legacy payloads working for ordinary merges. Proposed contract:

| Route | Behavior |
|---|---|
| `POST /merge` | Authorize and capture branch/source/strategy, then start analysis. Return terminal result, durable pending operation or accepted job with operation ID. |
| `GET /merge?branch=…` | Return status, actor permissions, generation, summary, blockers and next actions. No mutation on read. |
| `GET /merge/regions` | Require operation and draft/candidate identity. Paginate by stable cursor. Return counts, causes, bounds, patches, choices and validation evidence. |
| `GET /merge/preview` | Read bounded geometry or inventory for base, ours, theirs or result, scoped to operation, group, candidate and optional region. |
| `POST /resolve` | Retain text behavior. For mesh actions require explicit group and scope, selected side/region or a validated private-upload identity, and expected generation. |
| `POST /merge/accept` | Authorize and record approval of the exact candidate. Apply it to the scratch operation. Report whether any blockers remain. |
| `POST /merge/regenerate` | Start only an approved mesh-only job with quota checks, explicit input digest and actor. Return job identity; surface cancellation and errors. |
| `PUT /merge` | Revalidate all approvals, locks, input refs and PR rules. Complete through core and conditionally publish. |
| `DELETE /merge` | Authorized safe abort, idempotent job cancellation, root release and scratch cleanup. |

1. Keep role checks, `protect_branch`, branch-name validation, merge ownership, safe paths, path locks and workspace pins. Check source and target ref expectations in the authoritative repository, including after a long job. A named branch resolved to a detached hash in scratch must retain its original ref in server state. A process-local Python `RLock` cannot prevent another writer from advancing refs.
2. Generalize `server/writes.py` and `server/pulls.py` to one scratch-operation lifecycle. Preserve `state.json` atomically and sync it, including actor, repo, source ref, expected IDs, strategy, PR number if any, core operation ID and generation. Protect the scratch directory across requests. Reconcile orphaned scratch and pins after restart; do not delete an unrecognized pending review.
3. Change PR cleanup so `finally` releases only terminal or safely abandoned scratch. On review, return a link to that **same** PR-bound operation. Keep the PR open until actual publication. Re-read required approvals, source head, target, CI status and any overrides at completion. A mesh approval cannot stand in for a PR review or required check on the merged result.
4. Preserve `server/workspaces.py` semantics: scratch and source have separate indexes with shared immutable storage. Import and verify exact result layouts/dependencies and any new derivations before advancing the authoritative branch. Use a Rust conditional publication method checking both named refs and locks under the same writer guard/transaction. Record the actor and expected parent. On a race, return stale state without marking the PR merged.
5. Make ref publication, PR bookkeeping and notifications retry-safe across their separate stores. Persist a receipt/outbox keyed by operation and published snapshot. Reconcile an interrupted PR update without performing another merge. Send `pr.merged` and refresh review/CI state only for an actual publication. Avoid double-charging computation.
6. Enforce authorized project-local access to previews and uploaded replacements. Limit concurrent analyses, output sizes, disk, memory, request payload, preview triangles and job time. Reject absolute paths, traversal, link escapes, device files, duplicate/colliding archive names and unexpected expanded sizes. Use the existing safe upload mechanisms. Never accept a server filesystem path as a client-selected regeneration source.
7. Use existing HTTP conventions: `403` insufficient authority, `404` missing/hidden operation, `409` stale identity, blocked continuation or competing operation, `422` invalid choice or unsupported input, `423` lock conflict. A pending review is a normal structured response, not a server error. A missing required chunk or failed job must be visible and retryable where safe.

### 13.2 Review interface

- Update `web/src/viewers/review/BranchActions.tsx`, shared API types and the pull detail/compare flow. Extract a dedicated mesh review component. Keep ordinary file rows unchanged. Render a group once with scope, source/target, actual origin evidence, candidate ID, policy, validation and counts.
- Show base, ours, theirs and proposed result, with synchronized camera and optional overlay. Blue = ours, green = theirs, red = unresolved, grey = unchanged. Support high-contrast outlines, labels and a legend so color is never the only cue. Distinguish agreed edits and interacting-but-valid regions from conflicts.
- Provide a keyboard-accessible region list sorted by severity and stable ID. Selecting an item focuses its true bounds, shows touched entities, affected patches, validation failures, changes that would be discarded and valid actions. Do not force hundreds of thousands of individual point selections.
- Build a bounded OpenFOAM preview path. Existing STL preview cannot render these files. Triangulate supported exterior faces for display with a source-to-display map. Provide clipping or an affected-cell surface for internal edits. Preserve source IDs through sampling, show displayed versus exact counts and report when a region is omitted. All resolution is by authoritative region ID. A sampled preview is never the acceptance oracle.
- Support initial loading, analysis progress, missing hydration, missing plugin, empty/deleted mesh, failed validation, stale candidate, restricted access, worker cancellation and restart. Fall back to exact tabular information and export when rendering is unavailable. Never show a green validation result for incomplete data.
- Distinguish **Accept proposed merge**, **Resolve region**, **Use entire side**, **Supply regenerated mesh**, **Finish merge** and **Abort**. Confirm destructive scope. Disable invalid actions using server capabilities; repeat validation server-side. Refresh on generation change, invalidate old previews and preserve selected region only if its identity survives.

## 14. Implementation sequence

Treat the following as work packages. Each may require multiple commits. Keep storage and merge changes independently reviewable. Every package includes local tests, documentation of changed behavior, architecture ownership and a clean relevant CI run. Never claim the full enhancement is complete after the storage patch or the directory guard alone.

```text
M0 baseline ── M1 revision reader ── M2 layout reuse ── M3 anchor selection
                      │                                      │
                      ├── M4 grouping ── M5 durable operations│
                      ├── M6 change analysis ── M7 validation│
                      │          │                 │         │
                      └──────────┴────── M8 composition ─────┘
                                           │
                      M9 operation coverage + M10 CLI/bindings
                                           │
                          M11 hosted review + M12 Workbench
                                           │
                        M13 generation ── M14 permutations
                                           │
                                  M15 local replacements
                                           │
                                M16 release qualification
```

The dependency column below is authoritative. Work that is safe to develop separately must still converge on a single operation protocol. Establish the minimal provenance and stale-input guard in M4; M13 supplies generation workflows. Until a capability is verified, use a grouped pause. Never expose an intermediate automatic path without its validator and recovery mechanism.

| Package | Depends on | Implementation tasks | Exit gate |
|---|---|---|---|
| **M0. Freeze baseline** | — | Record HEAD, dependency versions, historical fixtures and current regression results. Add small failing reproductions for lost delta reuse, mixed-file merges, regional edit preservation and unsafe manual resolution. Keep reproductions in their owning fixes if CI requires every commit green. | Reproduce the current failure modes in disposable repositories and preserve golden bytes for raw and v1. |
| **M1. Revision model** | M0 | Build canonical inventories, role views, pinned-tree materialization, diagnostics and source map primitives. Add exact wire framing helpers with round-trip fixtures. | The same typed mesh read from raw, v1, missing cache and an alternate valid layout has the same inventory and parsed values. No repo writes during read-only comparison. |
| **M2. Layout selection and transfer** | M1 | Audit `upsert_layout` callers, preserve usable current layouts on ordinary ingest, separate explicit conversions, reconcile transfer closure, support alias and branch evidence. | No duplicate data upload on ordinary identical re-add. Opposite-order cross-clone test passes; corrupt layout cannot replace a valid one. |
| **M3. Consecutive deltas** | M2 | Introduce `Anchor` and storage plans, split pricing/persistence, implement verified tuple extraction, mixed-head policy, forced checkpoints, supported fallback reasons and group cost telemetry. | Multi-revision, fork/merge, post-GC, bundle, lazy and historical tests pass. Every layout is flat. |
| **M4. Group safety** | M1 | Add union-of-trees prepass, dependency inventory, move/delete rules and managed-origin classification. Route all merge adapters through group detection. During development return controlled refusal for unresolved mesh merges until M5 supports durable state. | No path can silently produce a mixed mesh. No changes for unrelated files. Stale generated output is caught even for a one-sided shortcut. |
| **M5. Durable review foundation** | M4 | Versioned migration, operation slot, immutable descriptors, roots, staged-overlay guards, journal recovery, safe abort, group side selection, full manual replacement capture and continuation checks. | Restart at every phase, abort, GC, backups and linked-worktree isolation pass. Older local binaries reject unsupported schemas. |
| **M6. Identity and region analysis** | M1, M4 | Implement stable-label proof, exact triple diff, incidence expansion, geometric broad/narrow phases, deterministic region graph and diagnostics. | Fixtures distinguish direct overlap from shared influence and detect spatial interference across unrelated labels. Ambiguity never becomes automatic. |
| **M7. Validation** | M1, M6 | Native geometry and structural validator, supported-shape declaration, check reports, failure cases and optional validator interface. | Independent expected volumes and geometry oracles pass. Invalid, unmeasured and unsupported candidates cannot be approved. |
| **M8. Direct three-way merge** | M3, M5, M6, M7 | Combine stable edits, create regional drafts, revalidate choices, derive immutable candidates, implement policy and exact application. Support raw-only installations. | Front/rear disjoint edits merge; shared-cell candidate requires review; same-vertex divergence pauses; mixed cases preserve every independent change. |
| **M9. Operation adapters** | M8 | Implement full semantic behavior in merge/squash/pull, replay, revert, graph rebase and stash. Centralize final checks, respect cursor and abort. | Same B/O/T and policy yield the same result through every applicable entry point; operation-specific parents and staging are correct. |
| **M10. Bindings and CLI** | M5, M8, M9 | V2 reports, legacy projection, PyO3 bindings, preview, region resolution, candidate approval, status, diagnostics, config validation and help. | End-to-end scripts using rebuilt bindings work offline. Old API consumers see a blocking pause. |
| **M11. Hosted operations** | M9, M10 | Durable server scratch, PR-bound approvals, exact conditional publication, preview/region endpoints, job lifecycle, permissions, locks and recovery. | Concurrent writers and duplicate requests cannot publish stale or partial state. A PR paused for review survives server restart. |
| **M12. Workbench** | M11 | Grouped review, 3D preview, accessible region table, policy and quality details, confirmations, error handling, job and restart support. | Browser test accepts one proposal, resolves one region, catches a stale preview and exercises fallback without 3D. |
| **M13. Generated meshes** | M4, M7, M10, M11 | Add managed-source declaration and complete generation receipts, trusted mesh-only job, external import/export, optional `checkMesh` and result invalidation. Coordinate separately with `talosci-openfoam`. | Combined geometry/settings produce a traceable result or an actionable regeneration pause. A missing plugin never breaks bare VCS. |
| **M14. Verified permutations** | M6–M10 | Implement bijection proof, inverse mapping, cycle/orientation checks, incidence, metadata remapping and ambiguous cases. Gate separately. | Randomized renumberings preserve every intended entity; periodic/symmetric witnesses stop. |
| **M15. Local topology and hybrids** | M7, M8, M13, M14 | Implement constrained interior replacement and mixed direct replay, complete dependency remapping and interface validation. Expose an explicit supported-subset flag. | Positive independent replacement fixture and all negative seam tests pass. Topology proposals require approval. |
| **M16. Release qualification** | All enabled packages | Cross-platform checks, clean installation, corpus runs, recovery rehearsal, docs, audit, compatibility and rollback. Publish measurements and remaining capability limits. | All applicable gates below have reproducible evidence; gated work is clearly labeled. |

### 14.1 Suggested first end-to-end implementation slice

Use a tiny supported, directly managed case with unchanged topology. Store B, O and T as raw. Run the same test later with opposite anchors. Implement the group planner returning a private draft, native checks, policy, a single approval and guarded publication. Prove the selected coordinates and parent identities through a fresh clone. Then enable automatic acceptance of the independent case. This slice exercises the reader, domain layer, persistence and review boundary before adding topology complexity.

**For each package, provide Neon’s reviewer with:** exact changed paths; assumptions about class, widths and role support; commands and outcomes; a failure witness or negative test; whether existing identities/configuration change; rollback instructions; and the next unimplemented gate. Keep architecture YAML updated in that same change set. Do not have a future contributor infer progress from a changed checkbox alone.

## 15. Verification matrix

### 15.1 Fixture design

Keep new regression tests reproducible and small. Suggested integration entry points: `crates/talos-core/tests/polymesh_vcs.rs` with focused sibling modules, a separate `crates/talos-core/tests/polymesh_merge.rs` driver with fixture modules, and existing `recovery.rs`, `safe_remotes.rs`, `mesh_golden.rs`, `ugrid.rs` and `vcs_integration.rs`. Register every test file in the owning subsystem. Avoid adding unrelated tests to an already long source file.

| Fixture | Construction | Independent oracle |
|---|---|---|
| F1: separated regions | A strip of at least 12 unit cubes, each split into six conforming tetrahedra using consistent face diagonals. Move a left-end vertex slightly in O and a right-end vertex slightly in T, with intervening unchanged cells. Preserve binary framing and all connectivity. | Construct expected `points` by replacing exactly two known 24-byte records in B. All other file bytes and modes equal B. |
| F2: shared valid cell | A tetrahedron with vertices `(0,0,0)`, `(1,0,0)`, `(0,1,0)`, `(0,0,1)`. In O lower the apex to `z=0.9`; in T raise the origin to `z=0.1`. Use consistently oriented faces. | Signed volume after combining is `0.8/6` for this ordering. Expect a reviewable interaction when other gates pass. |
| F3: inversion | Same tetrahedron. In O lower the apex to `z=0.4`; in T raise the origin to `z=0.6`. | Each side has signed volume `0.4/6`. Combined volume is `−0.2/6`. Mandatory failure even with automatic overlap enabled. |
| F4: regional disagreement | Extend F1 with a central vertex edited differently by O and T, plus a fourth point moved identically on both. | Expected output from hand-selected triples. One divergent edit, two exclusive edits and one agreed edit. After resolving middle to T, left O and right T remain. |
| F5: spatial collision | Two disjoint closed components separated by a gap. Move each toward the other so either alone is disjoint but the combined boundaries intersect. | Explicit intersecting face pair or containment witness. Zero shared vertex labels. |
| F6: repeated/symmetric geometry | Repeating periodic ring with each sector rotated by 0.9 sector, duplicated coordinates on distinct boundaries, repeated polygon cycles and a deliberately ambiguous map. | Trusted stable labels stay stable under explicit direct edits. Nearest-only permutation evidence must fail. |
| F7: reordered mesh | Seeded point/face/cell permutations, rotations, reversed winding with consistent incidence, patch and face-zone maps. Include a known authored edit. | Generator retains inverse bijections and exact expected mapped edit; compare complete oriented incidence independently. |
| F8: local replacements | Two interior cavities with intact outer rings, each independently subdivided while preserving triangulated interfaces. Include an exterior direct movement. | Construct expected union from known cavity definitions. Verify intact exterior membership, exactly one copy of each seam, complete volume and zone membership. |
| F9: generated case | Two tracked triangulated surfaces plus typed mesher settings and a trusted deterministic fixture worker producing exact files and a complete receipt. Branches change independent inputs as in section 7.4. | Compare merged recipe input identities to the receipt. Assert one authorized generation and zero solver runs. |
| F10: history series | Existing `make_mesh` generator plus coordinate-only edits, one-time large transition, reversals, differing branch checkpoints and reused siblings. | Independently retain every expected file inventory, active layout ID before aliasing, exact stored byte counts and all parent IDs. |
| F11: unsupported and partial | ASCII, compressed siblings, incompatible widths, malformed offsets, symlinks, partial mesh, ignored tracked files, missing data, unsupported coupled/time cases. | Raw storage retains original bytes when eligible; unsupported synthesis fails closed with precise reasons. |

For F1, generate each unit cube's tetrahedra by following the six permutations of the x, y and z unit steps from the lower corner to the upper corner. Orient each tetrahedron positively and deduplicate shared triangles. This keeps all faces triangular after a single-point displacement. Use exactly representable small offsets such as `1/64` of the cell width. For F8 start with a wider volume of the same lattice. Select two disjoint strictly interior tetrahedra with separated intact support rings. In each selected tetrahedron insert its centroid and join it to each original face, producing four positive tetrahedra with the same outer triangles. For the combined mesh expect two more points, six more cells, twelve additional internal faces and unchanged exterior patch membership.

Use a correctly ordered analytic tetrahedron for F2/F3. With zero-based labels in the order listed, outward face cycles are `(1,2,3)`, `(0,3,2)`, `(0,1,3)`, `(0,2,1)`. Use owner zero on all four, no internal neighbours and one ordinary boundary patch starting at zero. The determinant of the three edges from the first vertex is `z_apex - z_origin`. Have the test calculate the determinant independently of production polyhedron code. The existing storage fixture deliberately exercises byte preservation; validate it before treating it as a physically valid merge oracle.

### 15.2 Storage and history acceptance

| ID | Exercise | Required assertion |
|---|---|---|
| S01 | R0 raw → four profitable complete revisions | Accepted roles use v1 and the same ordered raw descriptors. Topology siblings share one patch when produced together. Every snapshot restores byte-for-byte. |
| S02 | Remove all working files, isolate a delta snapshot by making a parentless test root, remove other roots and run immediate GC in the disposable repo | Old base layout and snapshot may disappear. All referenced raw chunks survive. No decoder requests an ancestor layout. Restore and independent comparison pass. |
| S03 | Points-only edit after topology delta, topology-only edit, boundary-only edit, zone-only edit and no-op | Correct changed members. No extra topology encode for points-only. No topology patch for boundary-only. No new chunks on no-op. |
| S04 | No-gain topology, reused points, unchanged delta sibling and mixed HEAD | Exact bytes restored. Mixed state explicitly reported. No incompatible base assembled. Explicit full raw checkpoint followed by a profitable delta succeeds. |
| S05 | Duplicate case directory, rename, re-add after choosing theirs, stash capture and pipeline ingest of the same bytes | Existing usable representation survives ordinary ingest. Reused content contributes zero new mesh chunks. |
| S06 | Force raw over an existing delta, inspect linked worktree, push and clone | Scope reported. Historical artifact IDs survive. Raw data complete before selection. Both local and remote forms restore, despite possible different selected layouts. |
| S07 | Same content on two independent clones, one raw and one delta, push in both orders | Complete selected destination closure. No dangling ref. Missing dependency fails before ref update. No needless ordinary alias uploads. |
| S08 | Corrupt, truncate, reorder or omit an anchor, patch stream or layout descriptor | Detect failure before publication. No silent raw fallback on corruption. Leave prior destination and selected representation intact. |
| S09 | Strict cost ties, repeated chunks within a patch or across roles, expensive layout JSON, extra base chunks and an early raw-cost cutoff | Cost agrees with an exhaustive independent enumeration. Shared chunks counted once; tie-break deterministic; rejected alternatives write no chunks. |
| S10 | Partial add, locked sibling, tracked ignored file, sparse member, lazy/filtered input and concurrent rewrite | Existing allowed add behavior retained; no lock bypass, accidental deletion, unrequested hydration or half-staged mesh. |
| S11 | Eager, lazy and shallow clone, offline checkout, hydration, bundle export/import, fsck and repository backup | Byte equality including EOF, working modes and exact inventory. Missing history follows existing restrictions; a complete layout restores without history. |
| S12 | Identical edit across raw-only, inherited R0, re-anchored A3 and different-parent B2 representations | Identical semantic changes and output hashes. Storage choices may differ. A and B histories remain separately restorable after a merge. |
| S13 | Section 4.6 with a change already present in B and a different change first introduced at C1 | The older change produces no false edit; the C1 contribution survives. A decoder spy observes no intermediate patch reads. |
| S14 | Independently chunk the same logical stream with different legal boundaries; repeat a hash at separate offsets | Physical plan keys distinguish boundaries, reconstruction preserves repeated bytes and pricing deduplicates the shared frame. |

### 15.3 Geometry, provenance and policy acceptance

| ID | Exercise | Required assertion |
|---|---|---|
| G01 | F1 both branch orders | Both changes retained, no conflict, same semantic result. No write to either parent. |
| G02 | F2 with review, validated-overlap, off and stricter protected-branch policies | Correct policy decision, exact same geometry under all permitted composition paths. |
| G03 | F3 under all policies | Signed-volume failure; acceptance unavailable; original working mesh preserved. |
| G04 | F4 choose O, T and B in separate runs | Only disputed record varies. All independent and common edits survive. Region ordering independent of iteration order. |
| G05 | Same point edited in different axes, bit-identical edit, one-ULP differences, `+0.0`/`−0.0` | Exact triple semantics. Never silently mix axes, erase a bit or invent averaged coordinates. |
| G06 | F5 and contained closed shell with no crossed triangle edges | Detect collision/containment without index overlap. Ordinary intended adjacent faces do not trigger false intersections. |
| G07 | F6, duplicated labels, many-to-one maps, multiple equal nearest candidates | Reject ambiguous correspondence; report evidence. Never infer entity identity from predictor IDs. |
| G08 | F7 seeded permutations, inverse map corruption, mismatched orientation and zone flip | Proven case transports to the intended entity exactly. Corrupt or uncertain mapping stops. |
| G09 | F8 independent cavity replacements, shared cut, moved seam vertex, missing face, non-manifold seam and duplicate cells | Only the conforming proven union reaches review. All other cases identify the interface failure. |
| G10 | F8 mixed direct move outside vs inside replaced region | Exterior edit preserved exactly for proven map. Removed vertex requires explicit remapping/reapplication. |
| G11 | O changes `points`; T changes only `faces`, `owner`, patch type, numbering or set membership | Never accept a file-wise combination by shortcut. Prove compatibility and validate or pause. |
| G12 | Addition/deletion, directory move, two unrelated cases, a time-specific `points` file and shared earlier topology | Correct three-tree union, location and affected scopes. Ours-only descendants participate in side choices and abort. |
| G13 | F9 known stale one-sided mesh, unchanged output with changed includes, conflicting CAD and missing declared input | Stale receipt caught even without a mesh file conflict. No generation before inputs are resolved. |
| G14 | F9 two valid outputs from same recipe, hybrid manual changes, untrusted incoming policy and absent plugin | No unrequested execution. Preserve both output choices. Actionable regeneration or review result. |
| G15 | Unknown origin with direct declaration, absent declaration and stricter project policy | Never claim inferred edit intent. Explicit declaration bound to policy digest. Correct review/block outcome. |
| G16 | Missing validator, unexpected `checkMesh` output, nonzero return, timeout, changed files, absent metric and later validator upgrade | Incomplete evidence blocks mandatory acceptance. Prior approval does not survive a material validator change. |
| G17 | Malformed face offsets, out-of-range vertex, repeated vertex, zero area, concave/warped unsupported face, non-finite coordinate and near-degenerate cell | No panic, huge unchecked allocation or invalid accepted mesh. Stable failure or inconclusive codes. |
| G18 | Multi-region coupled patches, decomposition and nonuniform fields whose entity numbering changed | Whole dependency set handled or blocked. No silent field misalignment or partial processor publication. |
| G19 | Same generator key with two distinct execution receipts, cache winner reversed, then GC and fresh clone | Each reachable snapshot resolves the correct receipt by ID. No invented deterministic output or double compute charge. |
| G20 | Source settings edit removes a previously referenced part, adds an include or changes units while the other branch changes geometry | Detect changed effective dependency closure; require the intended part and frame to be reconciled before generation. |
| G21 | A large translation, nearly coplanar faces and two cells sharing one vertex but overlapping elsewhere | Robust predicates agree or return inconclusive. The shared vertex does not excuse extra overlap. |

### 15.4 State, recovery and public surfaces

| ID | Exercise | Required assertion |
|---|---|---|
| R01 | Preview, close, reopen, accept using candidate ID, force fresh checkout | Exact reviewed inventory, hashes, modes and deletions. Zero reruns of composition or meshing during acceptance. |
| R02 | Update target only, source only, both, named ref deletion, detached input, policy edit, dependency edit or stale UI request | Correct comparison guard, stale error, no unauthorized publication. Detached immutable sources remain valid when unrelated refs move. |
| R03 | Resolve one region while another reviewer acts; retry acceptance and completion requests | Single successful generation transition. No double commit, duplicated receipt, dropped region, duplicate charge or repeated webhook. |
| R04 | Fresh untracked file, local regenerated mesh, new mode or symlink, conflicting lock, unapproved deletion | Resolution and abort preserve user work. Full manual adoption succeeds only after preflight; accepted files exactly match the imported set. |
| R05 | Resolve ours, regenerate, stage only `points`, invoke `merge --continue` and direct commit | Both refuse the partial resolution. Full replacement plus validation/approval succeeds. |
| R06 | Multiple meshes and ordinary text conflicts, two approvals and a changed input bound to only one group | Unrelated decisions survive. Changed group requires new approval. No finish before all groups and files are clear. |
| R07 | Interrupt after capture, after side-file sync, after candidate persistence, during validation, after first filesystem replacement, before DB commit, after DB commit and during cleanup | Reopen either recovers old consistent state or finalizes the exact committed result. No lost original, dangling root or partial approved group. |
| R08 | Run GC dry/real, fsck, backup/restore during review in main and linked worktrees | Pending roots survive or an explicit safe GC refusal occurs. Scratch corruption fails closed. Successful cleanup releases only unneeded roots. |
| R09 | Migration from each prior version, WAL with live rows, prior backup, pending legacy merge, invalid future version, interrupted migration | Restorable backup, no object-ID changes, correct worktree scoping. Older binary rejects upgraded local index. |
| R10 | All operations in section 11 including abort, skip, no-commit, squash, stash index/pop and graph rebase second parent | Correct before/after trees, original authorship, ordered parents, validation invalidation, cursor and stash retention. |
| R11 | Every CLI action in text and JSON, invalid argument pairing, legacy API and rebuilt bindings | Correct payloads, exit conventions and action scope. Legacy API cannot bypass an unresolved region or approval. |
| R12 | Hosted branch and PR merge, owner/admin/reader, lock change, service restart, source race after scratch creation, interrupted post-publication bookkeeping | PR stays open during review. Publication occurs only once with exact authorized candidate. Release pins on terminal paths. |
| R13 | Workbench inspect, select region, swap camera, accept, resolve, revalidate, reload and abort; retry old tab | Correct per-region actions, stale state handling, keyboard operation and visible whole-side scope. No server mutation from viewing. |
| R14 | Preview budget exceeded, internal-only region, no WebGL, feature disabled, omitted/filtered source and missing plugin | Accurate tabular fallback and next action. No fabricated 3D or success claims. |
| R15 | Scratch disk full, worker cancellation, permission change and process restart while analysis runs | Bounded cleanup, no leaked active slot or stale publish. Late worker cannot commit. Retry from last durable state. |
| R16 | Pending source dependency with no per-file conflict rows, then checkout or direct commit via legacy API | Pending result remains visible and blocks each bypass. Authorized recovery and abort remain usable. |
| R17 | Stash index, saved workspace and current branch differ as in section 11; repeat with an unstaged reversal | Exact expected W and I, no loss of current-only edits; failed pop retains both stash trees. |
| R18 | Two groups approved successively under one operation, then alter the input of one group | Request generation advances on each mutation. Only the affected comparison and its dependants lose approval. |

### 15.5 Properties to run across deterministic seeds

- Identity: `merge(B, B, X)` and `merge(B, X, B)` select X at the content layer. `merge(B, X, X)` selects X once. Generation policy can independently block publication.
- Symmetry: for disjoint edits swapping O/T gives the same resulting mesh and reason set after relabeling side names. Merge parent order, human-facing side names and operation-specific candidate IDs can differ.
- Locality: changing a resolution for region R cannot alter selected records outside R and its explicitly reported dependencies. Compare complete inventories or source maps, never a few sampled vertices.
- Representation invariance: compare raw, flat delta, mixed representations and opposite anchor layouts. Run CPU-only with one and multiple workers, warm and empty cache; optionally repeat with the GPU plugin. Entity correspondence, semantic outcomes and exact merged bytes must agree.
- Conservation: every authored modification has one attribution: preserved, identical, explicitly superseded, unresolved or invalid. No silently lost edits. When a result adds or removes cells, check membership and topology in addition to aggregate volume.
- Recovery: invocation interrupted before durable publication leaves no new visible ref. Repeating a completed operation cannot produce another snapshot or lose an accepted decision.
- Resource behavior: use adversarially skewed buckets, long paths, huge declared counts, many tiny regions and high vertex degree. Assert a bounded diagnostic or explicit `resource_limit` under configured caps. No unchecked count-to-allocation or unbounded API response.

### 15.6 Real-data qualification

1. Start with [corpus/README.md](corpus/README.md). Honor dataset licenses. Use a new scratch directory on a disk-backed filesystem outside every input. Never edit the original corpus, its hardlinks, an existing case or someone else's checkout. Record the data manifest, host, free space and fixture provenance.
2. Windsor: use the documented controlled round trip, or the existing local `../talosci-corpus/polymesh-windsor-validation.r0alwG` if still present after verifying the inventory. Create disposable copies for additional motions. Use **physically separate** front/rear test edits confirmed by incidence; add a shared-cell pair, a direct contradiction and a post-merge edit. Label synthetic edits as controlled. The existing controlled sample changes connectivity too; do not use it as a points-only oracle.
3. DrivAer 2a → 2b: run the existing release benchmark on the documented seven-file cases. Record counts of matched, ambiguous and unpaired entities, complete layout/anchor identities and frame costs. Treat this as a pair of revisions, not evidence of long-history drift or reliable local remesh merging.
4. Add a separate series harness accepting arbitrary valid group inventories. The existing `polymesh_vcs_bench` insists on exactly seven files and a pair. Compare a no-op, tiny motion, rigid movement, pure reorder, local addition, abrupt redesign plus ten small edits, gradual drift, reversal and fork/merge sequence. Run the same edits from clean repositories under raw CDC, baseline alternating behavior and the proposed planner.
5. For every revision compare all restored filenames, bytes through EOF and modes against independent expected files. Repeat for a fresh eager client, lazy hydrate and a parentless retained delta where applicable. Include a source and target with different current representations. Verify exact branch parents and checkout after GC.
6. Before enabling any adaptive checkpoint heuristic or broader topology default, obtain real multi-revision cases from multiple sources. Aim for at least three independently sourced models with five or more revisions apiece, including a real fork. If unavailable, retain safe defaults and describe the evidence gap. Do not extrapolate from a single pair.

Example existing benchmark, with paths obtained from the corpus instructions:

```bash
RAYON_NUM_THREADS=8 cargo run --release -j 1 -p talos-core \
  --features profile-polymesh --example polymesh_vcs_bench -- \
  "$BASE_POLYMESH" "$TARGET_POLYMESH" "$SCRATCH_DIR"
```

### 15.7 Implementation verification commands

Run from the host repository root using supported tool versions in [CI](.github/workflows/ci.yml). Review changed hand-maintained YAML before refreshing generated inventories. These are instructions for the future implementation; record actual runs in its PR.

```bash
cargo fmt --all -- --check
cargo clippy --workspace --exclude talos-py --all-targets -- -D warnings
cargo test -p talos-core --test polymesh_vcs
cargo test -p talos-core --test polymesh_merge
cargo test -p talos-core --test mesh_golden
cargo test -p talos-core --test recovery
cargo test -p talos-core --test safe_remotes
cargo test --workspace --exclude talos-py
cargo test --release -p talos-core --test m6_measurements -- --ignored --nocapture
```

`polymesh_merge` is the proposed integration target. Also exercise historical v1 files and the library's existing point, topology and CAS tests; `mesh_golden` alone covers a different codec. Run the Rust matrix on supported Linux x86/ARM and macOS. Add platform-specific coverage for atomic publication, links and permissions.

```bash
uv sync --locked --no-dev --python 3.13
.venv/bin/python -c "from talos_ci import TalosRepository"
uv sync --locked --extra mcp --extra cad --extra sso --python 3.13
uv run --no-sync maturin develop
uv run --no-sync ruff check python tests
uv run --no-sync pytest -v
```

Use a disposable checkout/environment for the bare-install step. Reproduce the optional-import and offline-init assertions in CI. Include `tests/test_workspace_history.py`, `tests/test_cli_worktree_history.py`, `tests/test_cli_workspace_regressions.py`, `tests/integration/test_integrity_cli.py`, `tests/integration/test_interchange_cli.py`, `tests/integration/test_workbench_hosted.py`, backup and new end-to-end tests. Verify the loaded `_native` extension comes from the rebuilt code.

```bash
npm ci --prefix web
uv run --no-project --python 3.13 --with-requirements scripts/quality/requirements.txt python scripts/quality/check.py --refresh
uv run --no-project --python 3.13 --with-requirements scripts/quality/requirements.txt python scripts/quality/check.py
uv run --no-project --python 3.13 --with-requirements scripts/quality/requirements.txt python -m unittest discover -s scripts/quality
npm run build --prefix web
npm test --prefix web
npm ci --prefix docs-site
ASTRO_TELEMETRY_DISABLED=1 npm run build --prefix docs-site
python3 scripts/check-site.py
git diff --check
```

From `web/`, install Playwright Chromium as required by CI and run the existing demo, geometry, models and plugin browser tests plus the proposed review suite against a disposable hosted instance. Include permission and persistence checks with two tabs. Run the separate OpenFOAM plugin's own `AGENTS.md` and CI instructions when changing that repository. Never introduce a host path dependency on the adjacent checkout. Record skipped hardware, solver or platform tests with exact reasons.

## 16. Performance handoff

### 16.1 Baseline evidence

Use the repository's existing measurements as motivation. They are historical, machine-specific results:

| Source | Result | Interpretation |
|---|---|---|
| [DrivAer storage](research/results/drivaer.json) | Raw base 4,221,001,108 framed bytes. With that base present, raw target adds 4,275,757,831; v1 target adds 1,344,648,290 plus 2,285,564 layout bytes. | The measured incremental framed-byte reduction is approximately 68.55%. A cold client also needs referenced base chunks. |
| [Parallel CPU run](research/results/polymesh-parallel-cpu.json) | One eight-thread trial: base ingest 141.331 s, target ingest 751.978 s, target commit 0.016 s, clean target checkout 349.365 s, peak RSS 6,791,504 KiB, sampled peak additional disk 22,742,142,976 bytes. | `add` and checkout dominate. Base and target are different meshes. A timing comparison between encodings requires running both on the same target. |
| [CPU stage profile](research/results/polymesh-profile.json) | Baseline add spent about 126 s materializing raw base streams, 395 s on the topology patch and 75 s on its trial. Checkout spent about 115 s on base streams and 174 s on topology. | Nested timers overlap. Separate I/O, matching, verification and publishing before deciding which changes are worthwhile. |
| [Windsor control](corpus/README.md) | One controlled point change and a face/owner/neighbour edit on a public mesh. | Useful correctness witness. It does not establish real-series drift or production merge throughput. |

### 16.2 Required instrumentation now

Extend existing opt-in `polymesh::profile` timers and structured reports. Include operation ID, phase, elapsed and CPU time, bytes read/written, unique chunks, peak RSS and scratch high-water mark where supported. Record counts and reason codes without logging private coordinates, input content or sensitive local paths.

| Phase | Counters to capture |
|---|---|
| Ingest | Inspection, stable target acquisition, hashing, candidate enumeration, base materialization, forward/reverse matching, topology matching, encoding, CPU trial, raw/delta pricing, layout publication and writer-lock duration |
| Merge | Ancestry and inventory, materialization by side, correspondence, incidence, region construction, contact tests, composition, native validation, plugin time, private writes and publication |
| Checkout | Missing dependency count, framed bytes fetched, base/patch materialization, point decode, topology decode count, cache reuse, hashing, sync, publication and peak temporary space |
| Review | Time to first summary and preview, exact and displayed entity counts, evidence size, approval latency excluding human time, recomputation due to invalidation |
| End to end | Total retained bytes after GC, incremental bytes per edit, cold clone and warm fetch bytes, branch-switch time, phase failures and actual fallback reasons |

Measure at least one cold and one warm path; for performance claims run repeated trials, report host, build, worker count, GPU availability, cache handling, median, dispersion and worst case. Verify every output before comparing timing. Do not add a benchmark threshold based on a single laptop run.

### 16.3 Extension points for the separate speed project

1. **Unchanged points blocks:** the current codec frames blocks of 262,144 points. Investigate copying verified compressed frames when the exact base identity, block boundaries, point count and source payload are compatible. Rebuild header/trailer and verify the complete target. Recompute reciprocal topology evidence where global changes invalidate it.
2. **Parsed data reuse:** cache disposable base spatial indexes, adjacency, region summaries and verified immutable materializations by input digest, role, algorithm and format version. Bound cache size; a cache miss or eviction only costs time. Never trust a previously published mutable workspace file as a cached base.
3. **I/O:** prototype direct verified range readers and streaming sinks, reduce repeated reads and temporary files, preserve ordering, full-hash verification and atomic publication. A v1 stream can still require full reconstruction. Keep the API open to a future indexed layout.
4. **Topology:** measure repeated face and cell matching, sorted-bucket I/O and CPU/GPU transfers. Reuse demonstrably unchanged regions and mappings only after proving unchanged context. Per-block coordinate independence does not imply independent connectivity.
5. **Storage evolution:** compare structural sharing of independently addressable blocks against current flat v1 and raw CDC. A new transform, dependency form or wire contract needs a new layout version, CPU reader first, historical fixtures, client capability policy, fsck/GC/remote/bundle coverage and its own rollout.
6. **Scheduling:** separate computation and verification from short writer transactions using pinned immutable inputs. Evaluate cancellation, progress and bounded parallelism before adding background repacking. Do not move correctness checks after publication to improve apparent latency.

The next project's first experiment should measure the same small point motion at revisions 2 and 50, plus a large remesh followed by small edits. Compare the amount of data read, decoded, searched, stored and transferred. A constant number of parent hops does not bound this work.

## 17. Release checklist

### 17.1 Documentation and ownership

- [ ] Keep [the architecture registry](docs/ARCHITECTURE.yaml), [planning directory](docs/future%20enhancement%20plans/README.md) and [backlog](docs/FUTURE_ENHANCEMENTS.md) aligned. Record delivery dates and evidence separately from the proposal date. Keep this plan distinct from descriptions of shipped behavior.
- [ ] Update `docs/architecture/{storage,index,history,repository,workspace,merge,polymesh,remotes}.yaml` for actual delivered invariants, algorithms, safety, recovery, dependencies, tests and ownership. Include `mesh`, `bindings`, `cli`, `server`, `workbench`, `pipelines`, `research` and `cuda` when touched. Refresh generated inventories after review.
- [ ] Update `README.md`, `corpus/README.md`, CLI help, `docs-site/src/content/docs/handbook/foam.mdx`, `reference/formats.md`, `reference/cli.md`, `modelling/models-and-formats.md` and `development/extending-storage.md` under that docs tree as relevant. Explain anchor vs merge base, outcome/approval semantics, raw conversion scope, support limits, offline expectations and exact recovery commands.
- [ ] Document API envelope, legacy behavior, permissions, job lifecycle, preview sampling, side-selection scope, policy examples and source-dependency declaration. Include a disjoint edit walkthrough, a reviewed shared-cell merge, a true conflict and a generated stale-input example.
- [ ] When implementing plugin work, update the independent `talosci-openfoam` registry, tests, worker versioning and deployment documentation. Preserve optional installation and the host contract.

### 17.2 Rollout and rollback

1. Introduce read-only diagnostics and the grouped safety guard first. Leave the existing delta opt-in intact. Validate historical readers and raw-only installs before enabling the new writer behavior.
2. Roll out direct merge in review mode on disposable and internal repositories. Record false positives, missed overlaps, unresolved cases, memory, disk and actual user decisions. After the mandatory matrix passes, enable independent direct edits under the selected policy. Keep advanced features individually gated.
3. Enable verified permutation, generated workflows and local replacements only with their positive, negative, rollback and recovery evidence. Document the exact supported subset. Never market arbitrary remeshing as solved.
4. Roll back automatic decisions by setting mesh auto-merge to `off`; retain grouped conflict handling. Disable new delta writes through `codec.polymesh_delta` without removing v1 readers. Allow ongoing reviews to finish under compatible checks or safely abort before a downgrade.
5. Before schema upgrade, take and test a complete repository backup, including index, audit, immutable objects, chunk dependencies, private pending state and registered worktree information. Rehearse recovery in a separate directory. A pre-migration index alone cannot account for later commits. Do not overwrite a live newer index with an old backup. Export newer history through a compatible path before a downgrade, or keep the upgraded reader and disable the feature.
6. Verify upgrade, downgrade procedure, retained audit history, legacy clients on published v1 content, fresh clone and fsck. Never ask a user to rebuild their only mesh or discard a pending authored result to recover.

### 17.3 Final acceptance demonstration

Run this sequence in a disposable repository and capture its report, expected inventories and actual snapshot IDs:

1. Import an authoritative supported mesh and commit a raw baseline. Enable the opt-in delta writer. Create several profitable consecutive revisions and prove flat reads.
2. Fork two branches. Force a different anchor on one. Edit separate regions in the same `points` file. Merge, verify both authors' exact coordinates, inspect both parents and check out all preceding states.
3. Fork again. Make two valid shared-cell edits. Show **Possible Auto-Merge**, inspect the proposed bytes and validation, restart the client, accept and prove the resulting mesh digest equals the reviewed digest.
4. Repeat while moving the source branch between preview and approval. Prove the stale candidate cannot publish. Abort without losing a user-created file.
5. Create a divergent mid-mesh edit with independent changes on both ends. Resolve one region and prove both independent edits survive. Repeat with a candidate that inverts a cell and demonstrate rejection.
6. Change geometry and meshing settings on different branches. Demonstrate stale-output detection, approved regeneration or validated manual adoption, exact receipt binding and invalidation of obsolete results.
7. Exercise proven permutation and independent interior remeshing when enabled. Show the corresponding ambiguous and incompatible cases stop with useful diagnostics.
8. Push, clone eagerly and lazily, hydrate, inspect and compare bytes through EOF. Exercise a backup restore and GC with a retained delta whose original anchor snapshot is gone. Confirm the private merge workspace is unnecessary for completed history.
9. Repeat review through the hosted PR flow. Prove an unauthorized approval fails, a restart retains the candidate, and the final authorized action publishes exactly once.

**Definition of done:** Every enabled behavior has a reproducible positive case, a negative case and a recovery case. Every authored edit can be accounted for. Every accepted mesh can be restored byte-for-byte without replaying commit history. A pending result stays private until its exact content and required approvals are verified. The next performance project can replace storage and execution strategies without changing what Talos considers the same mesh or a safe merge.
