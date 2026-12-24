# Rechecking a stored graph

This Linux lab tests whether a catalog of verified bytes can safely replace a fresh check of stored history.
It uses generated repositories under the system temporary directory. It accepts
no repository argument, opens no network connection and keeps the catalog in memory.
Use an isolated Python 3.13 environment with the server dependencies and a release
build of the matching native extension. Choose an empty private scratch directory
on the disk being measured. Keep build activity separate from timings.

From the project root with that environment active:

```sh
python -m pytest -q tests/test_transfer_limits_lab.py
PYTHONPATH=research/benchmarks python -m transfer_limits.study
```

Capture standard output in a new file outside the checkout. A complete run exits
zero and emits a JSON plan, then `setup`, ten alternating `pair` records and
`verified` for each of two histories. Group by tip. Preserve incomplete runs as
failures. Input bytes use seed 20261224. New commits can have different identifiers
between invocations. Each pair reuses the same stored history.

- `preflight` runs the hosted publication preflight with historical path checks and
  storage confirmation. `revalidate` adds verified export of each encoded member,
  catalog reconstruction and comparison with the original trusted digest.
- `lookup_only` receives the previously verified inventory, generation and digest.
  It cannot see later changes in the store. `confirm_only` calls the live storage
  checks for the known keys, omitting graph discovery and historical path checks.
- Each timing has wall and process CPU nanoseconds. Compute the median of
  `revalidate.wall_ns / preflight.wall_ns` within each history. The two controls
  follow the pair. They are separate measurements.
- `setup` includes the first full check and catalog build. `verified` reports opening
  and rebuilding separately, after checking for stale and truncated catalogs.
  Peak RSS is cumulative for the process, including fixture creation.

The command excludes indexing, final publication, real pack installation and
power loss. The tests exercise absent and replaced historical files in their own
temporary stores. The catalog must never authorize a reference change.

## Results

On `83003d7` with Linux, ext4 and Python 3.13, ten warm pairs per history
compared hosted preflight with the same preflight **plus** verified export,
catalog rebuilding and comparison. Each history reopened with an identical
catalog. Times are medians in milliseconds.

| Snapshots / keys | Preflight | With rebuild | Paired ratio (95% interval) | Lookup only | Confirm known keys | Catalog / encoded bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 4 / 212 | 27.48 | 43.19 | 1.55 (1.51–1.65) | 0.87 | 14.25 | 45,416 / 1,117,086 |
| 51 / 444 | 63.98 | 95.38 | 1.45 (1.31–1.73) | 1.85 | 33.51 | 97,769 / 1,558,086 |

The intervals resample whole pairs 10,000 times with seed 20261224. This
single-session study measures the overhead of this particular in-memory catalog.
It cannot predict end-to-end push time or the cost of a future immutable store.

With the tip and modeled generation unchanged, the [tests](../../../tests/test_transfer_limits_lab.py)
deleted or replaced a historical object, layout or chunk. Replacements preserved
file length. The old catalog matched in all six damaged stores. Even a new
inventory walk listed the same keys for both damaged chunk cases. Live checks
rejected all six and succeeded after restoration.

**Keep live verification on loose storage.** A catalog digest describes the
bytes present at construction. Writers using older versions or linked worktrees,
layout reselection, garbage collection, changes to promises, recovery, restore
and external replacement can invalidate that observation. A reusable proof
would require immutable generations covering every writer and a way to recover
from torn or stale indexes. Paths, policy, leases, path locks, conditional
updates and audit receipts still require live checks.

See the [hosted transfer measurements](../transfer_study/README.md#hosted-transfer-diagnostics)
for the repeat-push workload that motivated this experiment.
