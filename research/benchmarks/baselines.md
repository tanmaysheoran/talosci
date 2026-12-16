# Compression and binary-delta baselines

On Debian, the benchmark uses `gzip`, `zstd`, `xz`, `lz4`, `xdelta3`, `bsdiff`,
`bspatch`, and GNU `time`. To install only the missing tools locally and run
from the repository root:

```sh
mkdir -p /tmp/opencode/mesh-study-tools
(
  cd /tmp/opencode/mesh-study-tools
  apt download lz4 xdelta3 bsdiff time
  for package in ./*.deb; do dpkg-deb -x "$package" .; done
)
.venv/bin/python research/benchmarks/baselines.py /tmp/opencode/mesh-study
```

The runner checks the local tools directory before `PATH` and takes an exclusive
lock on `/tmp/opencode/mesh-study.lock` for the whole measurement pass. The input
root must have `base`, `local`, `permuted`, `permuted10`, and `unrelated`
subdirectories, each containing `points`. Results go to
`research/results/baselines.json` by default.

Each target has six standalone compression rows and two binary-delta rows. All
three decodes per row must equal the entire original target byte for byte. The
top-level `base_snapshots` also records three trials for each of the six base
compression methods.

`bytes` is the complete standalone target stream or patch. `base_bytes` is the
separate compressed base snapshot, using the same codec for standalone target
compression and zstd-3 for deltas. `base_plus_target_bytes` adds the two storage
costs. Delta decode assumes the plain base is already available; its timing
excludes base decompression.

Encode and decode times are median wall seconds for the CLI invocation,
including GNU time wrapper startup and normal filesystem I/O but excluding
byte verification and hashing. The benchmark does not drop kernel file caches
or force writes to disk. The worker runs one encode or decode command at a time
with single-threaded codec settings. Each per-trial RSS is GNU time's Linux
child maximum resident set in KiB for that command; `rss_kib` is the largest
reported encode or decode peak across the three trials. This excludes Python
and the GNU time wrapper and is not a sum of process peaks.
