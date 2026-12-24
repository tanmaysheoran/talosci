# Same-file stress test after all waves

**P4-20 · proposed 24 December 2026 · deferred.** Run only after the transfer waves
are complete and each conditional Wave 6 experiment has a recorded decision. Freeze
the resulting build and settings before collecting any data. Q owns the correctness
checks and B owns the measurements. This is a separate follow-up to the
[Wave 5 checks](PROGRESS.MD).

The question is how long a team takes to publish and recover multiple edits to one
file. A fast rejection can leave another engineer with minutes of work. Measure the
first response and the time until every edit has an explicit outcome.

## Workloads

Start from a pinned revision in a disposable lab. Give each writer a different
identity, clone and process. Use the same relative path in every clone. Seed each
edit with a writer ID, round and sequence number. Record the base hash, intended
patch, expected bytes and mode before starting. Keep the expected results outside
the repository under test.

| Scenario | Schedule | What to check |
| --- | --- | --- |
| Serial control | One writer makes 1, 10, 100 and 1,000 edits to the same file. Compare pushing every commit with pushing the same history once. | Restore every revision. Plot latency against history depth and report total elapsed for each schedule. |
| Burst of independent edits | 2, 4, 8 and 16 writers change disjoint lines or byte ranges of one file from the same tip. | One conditional update wins the first race. Reconcile the remaining edits explicitly. Check every intended change exactly once. |
| Overlap | Repeat the burst on adjacent lines, then on the same line or bytes with distinct values. Include a mode-only change. | Record rejected pushes, clean merges and conflicts separately. Preserve both inputs on conflict. Compare the resolved bytes with a predeclared decision. |
| Sustained contention | Repeat each burst for 30 rounds. Also let writers start their next edit immediately after reconciliation for a fixed five-minute run. | Show queue growth, slow writers, timeouts, retries and throughput over time. Keep unfinished work in the results. |
| Locks and recovery | Repeat with a path lock held by one writer, a stale lease, a disconnected writer before publication and a lost response after publication. | Reject unauthorized changes, read back uncertain tips, preserve recoverable edits and check for duplicate ref changes and notifications. |

Use a small text input, a seeded 64 MiB binary with 4 KiB edits and a pinned,
validated engineering file. For binary and engineering cases specify the supported
merge policy in advance. Keep unresolved alternatives on separate refs or in
recoverable workspaces. Require explicit resolution for incompatible changes and
rerun relevant engineering checks. Include a different-file control at each writer
count to isolate contention on the path from contention on the branch.

## Timing and verification

1. Prepare the clones before each burst and verify that all writers observed the
   same tip. Release them at a barrier. Record actual start skew. Run a second
   schedule that stages the uploads first and releases only the conditional updates
   together. Keep these results separate. Do not share one working directory.
2. Use monotonic time for each worker's edit, add, commit, push, wait, fetch,
   reconciliation, retry and restore. Use one coordinator clock for elapsed time from
   release to first response, last response and verified convergence. Record server
   queue and lock wait, lock hold, confirmation, indexing and publication separately.
   Never sum overlapping client durations as wall time.
3. On stale state, retain the losing commit, fetch the winning revision and apply the
   declared merge or conflict policy. Bound retries and time per round in the run
   manifest. Record the cost of any scripted resolution separately. Stop and report
   an unresolved outcome when the budget expires. Never force through a stale lease.
4. Reopen from a fresh client. Check hashes, modes, parents, branch tips, lock
   ownership, tracking refs, audit receipts and recovery records. Account for every
   edit as applied, explicitly resolved, rejected or still recoverable. A silent
   overwrite, false success, missing edit or unrecoverable conflict invalidates the run.
5. Follow the transfer scorecard for pairing, cache state, profiles, repetitions
   and evidence. Compare the frozen durable baseline and final configuration. Include
   Git and Git LFS only for equivalent operations and lock policies. Keep each seed,
   edit schedule and failure, including incomplete trials. Resample whole rounds
   across independent blocks. Writers in one burst share a server and a branch.

Report by workload, file size, writer count, history depth and network profile:
elapsed median and maximum, p95 only with at least 30 independent samples,
successful edits per second, per-writer wait and retry counts, conflicts, timeouts,
unresolved edits, bytes sent again, CPU, peak memory and scratch usage. Show the
slowest writer and the first concurrency level where throughput stops improving.
Attach redacted raw timings and the outcome ledger. No verdict until the byte,
history and recovery checks pass.
