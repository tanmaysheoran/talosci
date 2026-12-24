# Transfer study harness

Measures complete Talos, Git LFS and Git workflows on the same inputs, over a
filesystem remote and a loopback HTTP server.

It needs:

- Linux 5.3 or newer, for `pidfd_open`, with `/proc` mounted, and Python 3.13. The harness itself
  has no Python dependencies.
- Hard links on the filesystems that hold inputs, results and output files. The harness uses them to
  create records without overwriting. The results filesystem must also support `flock` on a
  directory, which allows one writer per run.
- Git with `switch`, `sparse-checkout set --no-cone` and `http-backend`. Tested with 2.47.3. The LFS
  arm also needs `git-lfs`.
- For a Talos arm, a virtual environment holding `talos` beside its `python`, with the native
  extension built from the revision under test. HTTP runs also need its server dependencies.
- `curl` for the hosted Talos lock measurements.

Run from the repository root:

```bash
export PYTHONPATH=research/benchmarks
study() { python -m transfer_study "$@"; }
```

Keep inputs, work and results in three separate directories outside the source tree.
Overlapping roots and symlinks are refused.

## Smoke run

```bash
study prepare smoke --inputs "$RUN/inputs"

study run --prepared "$RUN/inputs/smoke-<digest>" \
  --work "$RUN/work" --results "$RUN/results" \
  --arm talos=talos:/path/to/venv/bin/talos --arm lfs=git-lfs --arm git=git \
  --transport fs --transport http \
  --units workflow --units startup --units locks --cache warm --timeout 120

study verify "$RUN/results/<run-id>" --prepared "$RUN/inputs/smoke-<digest>"
study summarize "$RUN/results/<run-id>" --output "$RUN/summary.json"
study compare "$RUN/results/<run-id>" --candidate talos --baseline lfs \
  --output "$RUN/comparison.json"
```

`prepare` and `run` print the directory to use next. Output files are never overwritten.

`--cache warm` leaves file pages in memory, which keeps a smoke run short. It is enough to check the
workflow. Omit it for cold-cache measurements. `compare` refuses to mix warm and evicted runs.

## Replay the original result

```bash
study summarize --historical original.json --output "$RUN/historical.json"
```

This recomputes the stored medians and lists every mismatch. Historical rows cannot be
passed to `compare`.

## Qualification runs

```bash
study prepare ahmedml --inputs "$RUN/inputs" --corpus /read-only/talosci-corpus

study run ... --arm base=talos:/base/bin/talos --arm new=talos:/new/bin/talos \
  --arm lfs=git-lfs --trials 5 --session monday
```

- Datasets are `ahmedml`, `starccm-grid`, `starccm-depth`, `formula-history` and `drivaer`,
  plus the generated `smoke` and `medium`. `datasets.json` lists each pinned path, hash and
  license. Do not redistribute corpus data.
- `--corpus` is the `talosci-corpus` root that holds `ahmedml/`, `starccm/`, `vehicles/` and
  `autocfd5-drivaer/`. Its `git-lfs/` directory holds old results, not these inputs.
- `prepare` copies sources and checks every pin. It never links to the corpus, refuses symlinked
  members and fails if a source changes during the copy. Pinned datasets are not staged on tmpfs.
- Formula drops every file named exactly `.gitattributes`, at any depth, and adds one study file at
  the root. Case variants stay as ordinary files and are listed under `exclusions.case_variants`.
- A path that matches a `.gitignore` rule is kept if the previous revision already tracked it, because
  `git add -A` continues to track it. It stays in the path, byte and mode manifests. `prepare` stops
  if an ignored path is new, which includes the first revision and a path deleted and added again.
- `run` and `verify` check the prepared manifest against `datasets.json` or the fixture definition,
  including paths, modes and topology, before using it. Inputs from an older harness must be
  prepared again.
- Repeat the same command with another `--session` label. A speed label needs 10 valid pairs
  over two sessions, or 30 pairs when the baseline median is under one second.
- HTTP cells with a Git or Git LFS arm never get a speed label, however many pairs they have. Their
  server is a laboratory host. A complete cell with equal contracts shows its ratio but stays
  `unmeasured`.
- Every unit checks free disk and memory first. Corpus runs refuse tmpfs.
- DrivAer needs about 15.34 GB free for `prepare`. Once the inputs are staged, `run` needs at least
  another 63.30 GB free with inputs and work on the same filesystem, and 6.5 GiB of available memory.
- Set `--family` to the number of cells covered by one claim.

## Options for `run`

| Option | Default | Meaning |
|---|---|---|
| `--arm NAME=SYSTEM[:EXE]` | required | `talos:/path`, `git-lfs` or `git`; repeatable |
| `--transport fs\|http` | `fs` | repeatable |
| `--units workflow\|startup\|locks` | `workflow` | repeatable |
| `--trials N`, `--seed N` | `1`, `20261223` | blocks, and the seed for arm order |
| `--session LABEL` | `session-1` | groups trials for the interval |
| `--cache evicted\|warm` | `evicted` | drop file pages before each timed command |
| `--timeout S` | `21600` | limit for each command |
| `--wire relay\|direct` | `relay` | `direct` omits byte and connection counts |
| `--protect PATH` | none | extra path that no root may overlap |
| `--resume RUN_ID` | none | run only the units that never started |

Exit codes: `0` complete, `1` failed or invalid evidence, `2` refused, `3` blocked by preflight.

- A blocked `prepare`, for example one short of disk or on tmpfs, exits `2` and leaves no prepared
  input.
- `run` exits `3` when preflight blocks a unit and every other unit completes. The blocked unit is
  recorded and the run is sealed. If any unit fails, `run` exits `1`.
- `summarize` exits `1` if any operation is invalid or any planned unit is blocked, failed,
  interrupted or missing. It still writes the output file, which lists those units under `units` and
  `missing_units`, and prints their number as `incomplete_units`.
- `summarize` pools several runs only if they pass the same compatibility check as `compare`. It exits
  `2` and writes nothing if a run is given twice or if the dataset, builds, harness, transports, unit
  kinds, limits, thresholds or host differ. `--historical` is not affected.

## Resume an interrupted run

Repeat the original command with `--resume RUN_ID`.

- Use the same work directory. The plan records its device and inode, so a copy or a recreated
  directory at the same path is refused.
- Each run and unit directory under the work root holds a `.transfer-study-owner` marker. A crash while
  one is created or removed can leave the marker missing or incomplete. Resume then stops and leaves
  that directory in place. Inspect it by hand, and remove it only once you are sure it belongs to the
  interrupted run. Then resume again.

## Evidence

Each run directory holds a read-only `manifest.json`, an append-only `raw.jsonl` in which every
record hashes the previous one, redacted server logs and `seal.json`. `verify` rejects any later
edit. An interrupted unit stays in the record as a failure, and `verify --unsealed` inspects a run
that has not finished.

`compare` gives each cell one label: `faster`, `at_least_as_fast`, `competitive`, `behind`,
`inconclusive`, `different_contract`, `unsupported`, `unmeasured` or `invalid`. It requires:

- The same dataset, builds, harness, transports, unit kinds, limits, thresholds and host in every
  run. Otherwise it refuses to compare them.
- A schedule in each run that holds every arm, unit kind and trial exactly once. An incomplete
  schedule is refused.
- Every planned trial finished by both arms, with the same number of samples. A gap leaves the cell
  `unmeasured`, and a failed unit makes it `invalid`.
- Equal recorded contracts in every pair and across trials. Unequal work is a `different_contract`
  with no ratio, and work that was not recorded is `unmeasured`.

## Contracts

After each clone, pull, switch and `fetch.noop`, outside the timed interval, the harness compares
HEAD, remote branch targets and the full parent graph with the published history. A shallow clone
must hold exactly its tip. Contracts record only shared terms such as commit count, branch names and
restored bytes. Revision hashes differ between systems and stay out of the comparison.

- `fetch.noop` is a `different_contract` cell between Talos and Git. Talos rechecks stored history,
  and Git compares references.
- Switch cells compare the finished tree and HEAD. Git LFS may download older payloads during the
  switch because its default clone holds only the tip.
- `lock.acquire`, `lock.list` and `lock.release` use the hosted lock API through `curl` for Talos and
  the `git lfs` commands for LFS. They do not compare two command-line clients.
- A blocked push counts only when the error names the locked path and its owner. Talos must also
  return HTTP 423. Any other failure stays a failure.

## Limits

- The Git arms use `git_http.py`, a small laboratory server. Product claims need a pinned Git
  LFS host.
- On a filesystem remote, an arm may hard-link its stored files instead of copying them. Those times
  do not measure a full copy. Each run counts the files shared between origin and remote, and
  `compare` names the arms that share them beside each filesystem transfer cell.
- Work trees hard-link the prepared blobs when both are on one filesystem, and copy them otherwise.
  Every unit that runs hashes the prepared input again when it ends.
- Servers run as host processes without containers, TLS or added network delay.
- Hosted shallow and partial Talos clones run only when the server advertises `subset-v1`.
  Otherwise they are recorded as skipped, with the advertised capabilities. Datasets without a
  subset skip both `clone.partial` and `partial.materialize`.
- A filesystem Talos clone records only the branch it checks out, so its branch list can differ
  from Git's. That cell is then a `different_contract`.
- Relay timings include a local proxy. The run records its round trip beside the direct one.
- Client peak memory cannot read below the launcher's own size, which each run records. Server
  peak memory covers the main process only, and server CPU time has 10 ms resolution.

## Hosted transfer diagnostics

These separate tests used release builds and verified loopback HTTPS. The
`transfer_study` command above uses plain HTTP for its own network runs.

On `66a7ab1`, four pairs alternated legacy and batch order on 64 seeded 16 KiB
files plus the ignore file. One edit replaced one file with a short line. The
operation reports matched. Request counts fell for the full push, clone and
repeat push. Fetching the edit took longer with the same number of requests.

| Operation | Legacy requests | Batch requests | Legacy median ms | Batch median ms |
| --- | ---: | ---: | ---: | ---: |
| Initial push | 332 | 9 | 6,090 | 2,288 |
| Full clone | 200 | 6 | 5,769 | 3,372 |
| One-file push | 274 | 10 | 1,409 | 346 |
| Repeat push | 270 | 7 | 1,215 | 187 |
| Fetch the edit | 6 | 6 | 98 | 222 |
| Repeat fetch | 1 | 1 | 50 | 57 |

### How much could replacing HTTP save?

On `83003d7`, each fresh process ran six operations over one authenticated
HTTP/1.1 connection with batching and both [server experiments](../../../docs/DEPLOYMENT.md#server-experiments)
enabled. This history had **three edits**. Keep the results separate from
the one-file comparison above.

For each operation, sum the disjoint client request intervals for `transfer/probe`,
`transfer/read` and `transfer/write`. Subtract the server's contained storage
intervals. Divide by the wall time of the entire operation, including control
requests. Two of the first five fetches left more than 20% unaccounted for.
Five fresh runs also measured and subtracted authentication and repository
opening within the same intervals.

| Operation | Median remaining share | Range in the five detailed runs |
| --- | ---: | ---: |
| Initial push | 1.58% | 1.57–1.81% |
| Full clone | 1.89% | 1.50–2.30% |
| Push three edits | 8.32% | 7.49–10.12% |
| Repeat push | 8.37% | 6.74–11.94% |
| Fetch three edits | 18.13% | 11.03–19.55% |
| Repeat fetch | 0% | No data requests |

The largest share was `(118.486 − 4.841 − 29.610) / 429.847 = 19.55%`.
This is an optimistic ceiling for replacing the serial data requests while
keeping control traffic, scheduling and storage work fixed. It includes TLS,
framing and client work. No run in the detailed series established the 20%
HTTP cost required to justify a separate TCP service. Talos retains HTTPS.

A repeat push sent no new payloads but still confirmed 212 keys at preflight
and again under the native publication lock. See the [catalog experiment](../transfer_limits/README.md#results)
for the cost and safety of reusing an earlier check. Neither study establishes
performance against Git LFS or through a production proxy. Matched histories,
shaped links, multiple hosts and independent sessions remain necessary.
