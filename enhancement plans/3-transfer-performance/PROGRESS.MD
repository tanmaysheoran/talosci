# Transfer performance: Waves 4 and 5

**24 December 2026 · `enhancement-1` · local experiments only.** Wave 3 parent
`66a7ab1369b2eb0d7a8c7a035cdc738dfcff8ba03af1a96014eb2491114c7fee`.
Keep the client on `legacy` and leave both server variables unset for normal use.
No repository migration, deployment or default change. Wave 0 was skipped by request.
Preserve the historical benchmark HTML and unrelated work.

## Wave 4: what changed

The release-build TLS trace separated storage, publication, indexing and callbacks. Of
3,376 ms for the initial push, 940 ms went to storing 65 new chunks. On a repeat push
the server checked 260 historical paths, using 34 ms of a 74 ms publication lock.
These individual profiles determined the experiments. They are separate from the paired runs.

- **D2 · grouped installation.** On a disposable server
  advertising `batch-write-v1`, `TALOS_GROUP_INSTALL=1` groups up to 64 chunk frames and
  16 MiB under one native write lock. Larger individual frames, layouts and objects use
  their existing paths. A new chunk still needs frame verification, durable directory
  creation, file sync and no-clobber installation. A prior or racing winner must match
  the exact encoding, verify and sync. Share only the final directory syncs, deepest
  first. The server reports a conflict or invalid member at the original page offset.
  Storage errors can leave visible, unconfirmed files. Retry verifies them afresh.
- **J1 · publication preflight.** `TALOS_PUBLICATION_PREFLIGHT=1`
  applies to every hosted branch or tag update, including legacy requests. One native
  inventory walk checks presence and can reuse artifact reads by exact ID and hydration
  requirement. It takes the normal repository write lock, which can run pending recovery
  before a push is accepted or rejected. Each distinct historical path still goes through
  `safe_path`. Both caches have limits and expire within the request. The server still
  confirms the selected graph including lazy content, checks policy and locks, indexes
  dependencies and separately verifies the conditional publication. No incremental
  traversal or proof survives between guards.
- **Final publication guard in both modes.** After indexing, the native hosted branch
  and tag methods rebuild and confirm the entire selected graph under the write lock,
  including lazy content inherited from known history. Previously a missing inherited
  chunk could escape the final check. The branch transaction rechecks lock rows,
  performs the logged conditional update and commits any lease rewrite record together.
  A late lock returns 423. A failed rewrite record leaves the previous tip intact.
  A branch or tag can commit before its reference receipt is delivered. The server
  now reports this as HTTP 500. After the underlying fault is resolved, reopening
  the repository delivers pending receipts idempotently.
- **Lock correction in both modes.** Wave 3 accepted a change to a locked file's executable
  bit when the artifact ID stayed the same. Hosted branch updates now compare both fields.
  The regression test verifies refusal, the original remote and tracking tips and the audit chain.
- **Post-publication errors.** A failure recording the push could return HTTP 422
  after the branch had already moved. The server now reports an ordinary audit or callback
  failure after publication as HTTP 500, tells the caller the update succeeded and asks
  them to fetch. Storage failures retain their separate safe error response. A reference
  update can survive without the separate push receipt. There is no automatic replay.

For setup and rollback see [server experiments](../../docs/DEPLOYMENT.md#server-experiments).
Install matching native and Python builds even with both switches off.
Drain writes before restarting. For an uncertain publication inspect the tip and audit history.
Retain recovery records and outstanding promises. Keep compatible subset service available
until partial clients can complete.

## Wave 5: local qualification

Sol and Luna reviewed storage and publication separately. Two Claude Code CLI workers
(`claude-opus-5-6`) supplied independent D and J patches. After review and isolated builds,
a third CLI worker received only the frozen combined source and two test files to write.
The coordinator owned integration, the crash guest and all builds and measurements.
A final read-only review by five Sol and five Luna workers found no blocking defects.

### Storage and publication evidence

All ten new cases passed on each of ext4 and XFS in disposable QEMU guests (40 distinct
exercise and recovery boots). The controller cut power at the requested event and remounted
the stopped image on a fresh boot. The local verifier classified these as **diagnostic**:
the source is modified. A separate shard on each filesystem passed C01 and all ten controls,
including corrupt expected output and a dangling reference. The combined verifier accepted
11 cases and ten controls per filesystem. C02–C24 were outside this diagnostic.

| Checkpoints | Required state on reopen |
| --- | --- |
| C25–C28 · file sync, first and last install, before the final group directory sync | Original graph. Any surviving new chunk has the original encoded and decoded bytes. |
| C29–C30 · final directory sync, page return | Both new chunks survive. Retry confirms them before the collection check. |
| C31–C32 · layout stored, layout selected | Both chunks survive. Only C32 has the new selection. The branch stays at the old tip. |
| C33 · publication returned | Check the returned and reopened branch against the independently prepared source tip, then verify history and payloads. |
| C34 · acquisition returned | Reopen the expected tracking tip and restore both parents and derivation data. |

C25–C32 replay the operation and run collection. C33 only collects. C34 does neither.
The verifier now checks these two actions separately. On both filesystems, one of two
installed chunks survived C28. Both survived C29 and C30.
This is why the final directory barriers must finish before any acknowledgment. The crash
cases exercise native calls. Separate HTTP tests exercise response failures and policy.

On the revised wheel a repeat push made 260 historical path checks with preflight off
and 65 with it on. The 212 per-key Python presence calls moved into one native walk.
Every configuration kept three Python confirmation calls, four snapshot index calls,
one guarded branch update, one push receipt and one notification.

Across the five operations below, grouped writes reduced chunk directory sync calls
from 1,947 to 1,876. Chunk file syncs stayed at 804. The final hosted guard costs
additional work: the earlier implementation counted 602 chunk file syncs and
1,563 or 1,492 directory syncs. The revised trace used tmpfs for syscall counts.
The earlier traces used disk. Neither trace supplies elapsed or durability evidence.

In a separate 51-revision synthetic history on the earlier build, a repeat push checked
3,315 paths on Wave 3 and 65 with both switches on. Each still indexed 51 snapshots, made one conditional branch
update, recorded one push and notified once. Both runs verified the 51 file versions and
all 447 stored frames. This exercise measures a repeated path in generated history.

### HTTPS timing with identical history

Five blocks on one Linux x86-64 host, loopback TLS, one HTTP client per workflow.
The client and server share a process. Each run used a new copy of the same Wave 3
repository: 64 seeded 16 KiB files plus the ignore file, three edits, a tag and the
original tip for the leased rewind. The batch client ran against a fresh server.
Snapshot IDs, transfer counts and byte totals matched across all configurations.
The harness checked stored frames, all three edits, the initial content, branch tips,
the tag and the audit chain outside the timers. Command startup is excluded.

Wave 3 uses its own release build. Off, D, J and Both use the revised release wheel
with the same required publication checks. Off disables both experiments. D enables
grouped chunk writes and J enables preflight. The order rotates within each block.
Compare Both with Off to isolate the switches from the added safety checks.

Median wall time in milliseconds. Ratios use paired observations from the same block.
Parentheses show 95% intervals from 10,000 paired resamples with seed 20261224.
Five blocks in one session are diagnostic.

| Operation | Wave 3 | Off | D | J | Both | Both / Off | Both / Wave 3 |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| First push | 2,458 | 2,358 | 2,324 | 2,147 | 2,192 | 1.01 (0.70–1.57) | 0.95 (0.41–1.00) |
| Three edits | 541 | 375 | 569 | 502 | 484 | 1.24 (0.70–3.40) | 1.37 (0.46–2.60) |
| Repeat push | 180 | 195 | 371 | 189 | 196 | 1.07 (0.30–2.80) | 0.86 (0.22–1.80) |
| Annotated tag | 180 | 218 | 180 | 146 | 157 | 0.72 (0.32–3.27) | 1.01 (0.58–2.01) |
| Leased rewind | 163 | 158 | 167 | 155 | 217 | 1.63 (0.34–1.70) | 0.81 (0.49–2.49) |

Whole-process CPU and wall-time range in milliseconds. Each cell shows median CPU
followed by the minimum and maximum elapsed time.

| Operation | Wave 3 | Off | Both |
| --- | ---: | ---: | ---: |
| First push | 703 (1,856–13,147) | 696 (2,112–5,827) | 732 (1,757–9,163) |
| Three edits | 280 (340–982) | 266 (316–2,172) | 363 (247–2,555) |
| Repeat push | 166 (142–1,836) | 181 (165–889) | 193 (131–1,579) |
| Annotated tag | 152 (137–1,722) | 181 (159–850) | 146 (130–1,746) |
| Leased rewind | 108 (107–1,784) | 146 (133–529) | 202 (132–890) |

**Decision: keep both experiments off.** All 125 timed operations matched the
expected reports and history. The lower sync and path counts did not translate into
a reliable latency improvement. With both switches on, median incremental push rose
from 375 to 484 ms compared with Off. Leased rewind rose from 158 to 217 ms.
All five paired intervals against Off include 1. The first blocks overlapped other
verification work on the host. Retain the outliers and repeat on isolated hardware
before making any performance decision. The Wave 3 one-file batch fetch regression
(three slower pairs out of four) also remains open.

In two earlier 1,024-record storage
diagnostics, grouping 64 at a time changed fresh installation in opposite directions.
The first took 10,191 ms versus 8,159 and 8,137 ms for the surrounding singleton runs.
The second took 6,616 ms versus 11,349 and 9,832 ms. Replays took 114 ms in each
grouped run versus 168/159 and 379/165 ms respectively. These are separate runs,
with one observation per window. They predate the racing-winner correction.

The earlier TLS series used independently created commits. In the third Wave 3 block
the incremental transfer reported 28,662 bytes versus 28,665. Repeat and tag each
reported 1,117,083 deduplicated bytes versus 1,117,086. Verified restores matched.
The original encoded inputs were discarded, so the cause of the three-byte difference
remains unknown. The repeat push in that block took 1,310 ms, within a 145–1,310 ms
range. The tag range was 142–1,634 ms. Keep every sample, including the interrupted
trace. Neither earlier series contributes to the table above or qualifies a speed claim.

### What qualification covers

The matrix combines the earlier release-wheel diagnostics with the targeted checks
on the final build listed below. The large-body disconnects, process restarts and
original corpus replay belong to the earlier series.

- **Installation:** exact payload and ordering checks, a competing no-clobber winner,
  file and directory faults, incomplete pages, original error offsets and oversized
  singleton fallback. If collection removes unreferenced uploads between requests,
  start a new push. A page acknowledgment does not pin a future publication.
- **Publication:** both parents, lazy and eager uses of one artifact, derivation-only
  data, invalid historical paths, corrupt old dependencies, path locks, access loss,
  leases, tag conflicts, delayed responses and competing writers. A lost batch response
  causes a read-back without a second conditional write. A separately initiated push of
  the same tip can record another push attempt; the reference does not move twice.
- **Recovery:** interrupt the client after confirmed pages at 10%, 50% and 90% of
  missing keys (rounded up to a two-key page), at the branch response and while
  deepening a filtered clone. Reopen after interruption, change capabilities and check
  tracking, locked paths, receipts, shallow promises, GC pins, transfer budgets, staged
  and untracked files. These are in-process client interruptions. The guest tests above
  cover storage crashes separately. Of 38 new keys, 4, 20 and 36 had reached the
  server at each cut. Retries sent exactly 34, 18 and 2. All three left zero client pins
  and returned server admission counters to zero. Collecting all new uploads immediately
  before the reference request blocked publication in both modes. A fresh push succeeded.
  A separate TLS replay restarted both client and server in new Wave 3 processes on the
  same stores. Legacy pushes sent the same remaining counts. After a lost branch response,
  fetch reconciled the tracking tip with zero writes. All four fresh clones matched.
- **Incomplete upload bodies:** disconnected TLS at 10%, 50% and 90% of a 1,067,706-byte
  page. Each server saw the exact prefix and released its permits. No chunk, reference
  or audit change survived. Each fresh request stored all 65 original chunks.
- **Limits:** the original historical rows replayed from the
  pinned JSON: 155 timed pairs, 147 lower Git LFS medians, 525 verified restores.
  The historical DrivAer `fsck` failure remains recorded. A missing or zero elapsed
  time invalidated the test comparison. There is no new real-dataset result.

### Interoperability and verification

The earlier combined build, before the final publication and racing-winner fixes,
ran the local transfer study for one warm and one
file-eviction trial on the same 25-file generated input, using filesystem and loopback
HTTP with the workflow and locking suites. Each trial completed 10 units, 238 valid
operations, 87 verified restores, zero invalid attempts and four explicit skips. Plain
Git skipped locking. The legacy Talos server lacked hosted shallow and partial clone
support and therefore skipped first materialization too. The evicted trial requested file
eviction; it did not restart the host. Smoke elapsed times overlap other checks and are
excluded from performance conclusions.

Both batch builds logged 19 probe, 15 write and 48 read requests per trial, and 110 HTTP
requests in total. Legacy logged no batch calls. The three Talos default hosted clones
used 4,198,400 allocated store bytes each. Every system restored 3,628,628 working bytes.
Only Git LFS shared files with its filesystem remote (six hard links). The comparison
tool marked all 49 Wave 3 comparisons unmeasured. Git LFS had 33 unmeasured and 17
different-contract cells. The hosted Git peers are laboratory servers.

The two candidate HTTP smoke runs sampled a peak server RSS of 106 MiB and a peak client
RSS of 60 MiB. The largest sampled free-space drops were 49 MiB warm and 15 MiB after
file eviction. Other checks shared the filesystem, so these drops cannot isolate scratch
space. The bundle includes individual samples and launcher baselines.

- **TLS:** 16 combinations of independently installed Wave 3 and candidate clients and
  servers, advertised or absent batch capabilities, and `legacy` or `auto`. Four negotiated
  batch, four automatically fell back and eight explicitly used legacy. All restored
  both branch tips and the tag with valid audit chains. A minimal conditional-write plugin
  made 19 requests with zero batch routes. Two simultaneous writers to one branch produced
  one success and one conflict. A Wave 3 reader restored all 13 changed files offline.
  Separate checks completed a filtered clone and three Wave 3 `mesh-cells-v1` revisions.
- **Storage:** a parallel collector and three 64-file groups left the original history
  intact. Replaying each group checked all 192 frames. Real hosted requests at the 16 MiB
  limit and one byte on either side confirmed exact bytes, singleton fallback and replay.
  TLS accepted and replayed one-record bodies at 64 MiB and one byte below it. The
  client refused to encode a body one byte over the limit.
- **Rust:** formatting, CI Clippy, 285 passed, three ignored on the final build. Both historical mesh
  golden checks passed. The ignored release measurement ran separately. The crash test
  ran in guests. The CUDA device case was unavailable.
- **Python 3.13:** the earlier release wheel passed 902 tests with 14 skips. The
  release mesh example was built and exercised separately. The build checks compared
  installed Python sources and native bytes with the wheel.
  The isolated D and J suites passed 64 and 82 tests respectively. Both experiments enabled:
  217 targeted passes. Two additional pre-publication GC cases passed separately. The bare
  wheel passed offline init, commit, integrity and status checks. Ruff passed.
  A separate 33-test run covered loopback SSH, filesystem, mocked S3 and mesh interchange.
  Forcing `batch` failed two tests that supply legacy-only HTTP clients. Both passed under
  `legacy`; all 33 passed with `auto`. An explicit `batch` setting requires support.
- **Final build:** all 16 regressions for late locks, missing inherited content and
  undelivered reference receipts failed as expected before the fix and passed after
  rebuilding. The targeted release-wheel suite passed 256 tests including these cases
  and the Rust mesh example. Both lease rollback cases passed separately. These
  functional runs and the repeated 16-way TLS compatibility matrix used tmpfs. The
  bare wheel also passed the offline checks with only its required dependencies.
  On disk, 63 publication, lease, safe remote and mesh tests passed. The 63 overlap
  the targeted suites above. Two competing writers returned 200 and 409, and the
  older reader recovered all 13 changed files.
- **Workbench and docs:** both built. 79 unit tests passed. Chromium static 10 passed/1
  skipped, hosted 2 passed/3 skipped and standalone 3 passed/1 skipped. Site, ShellCheck
  and Compose checks passed.
- **Registry:** the isolated commit passed with 739 files, 19 subsystems and 103
  documented length exceptions. With the existing local plan and study included,
  the reviewed copy passed with 761 files and 105 exceptions. The 1,624-line untracked historical HTML still exceeds the shared scanner's
  600-line limit. Six quality and 42 durability harness tests passed.

### Decisions and next steps

| Area | Recommendation | Owner and next check |
| --- | --- | --- |
| Grouped chunks | Lab only. Keep `TALOS_GROUP_INSTALL` unset. | D: repeat the 64-frame window on separate storage classes. Break down shard creation and required file syncs. Retain all barriers. |
| Publication | Lab only. Keep `TALOS_PUBLICATION_PREFLIGHT` unset. | J: rerun leased rewinds, repeat and incremental pushes under contention on long, branching histories. Keep the complete inventory. |
| Client and service | Keep `legacy` and the existing opt-in capabilities. | Q: rerun the failure matrix on the release build and apply the transfer scorecard before considering a canary. |

After all waves, run [P4-20: same-file stress testing](same-file-stress.md). This is deferred.
Measure repeated edits, simultaneous writers, conflicting changes and time to verified recovery.

Release still needs the complete clean ext4/XFS matrix (44 runs plus controls per filesystem), the supported platform matrix, real
histories and the matched corpus, a second host, shaped links, GPU cases and enough independent
paired sessions. Peak memory, workspace high-water marks, traffic after a process kill and
the cost of recovery on production-size transfers remain open. No TCP experiment, rollout
or Git LFS performance claim is authorized by these checks.

Local evidence: `~/.local/share/opencode/files/docs/talos-wave45-FGRUukwH/`. Start with
`ledger`, `bundle/manifest.json`, `hosted-guest/controls.json`, `hosted-guest/diagnostic/`,
`paths` and `approved.patch`. The redacted bundle contains build identities, pinned TLS
samples, earlier runs, smoke journals, verification, interoperation and remount results. The original
HTML is unchanged. Keep the working copy local.
