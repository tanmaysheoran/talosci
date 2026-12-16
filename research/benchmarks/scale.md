# Scale and cross-domain mesh comparisons

From the repository root on Linux, with Python 3.13, curl, Zstd CLI, Cargo,
and `flock` available:

```bash
mkdir -p /tmp/opencode ../talosci-corpus/scale
flock /tmp/opencode/talos-large-study.lock \
  cargo build --locked --release -j 1 -p talos-core \
    --example polymesh_points --example study_cdc
PYTHONDONTWRITEBYTECODE=1 flock /tmp/opencode/talos-large-study.lock \
  python3 research/benchmarks/scale.py ../talosci-corpus/scale \
    --time-bin /usr/bin/time
```

Omit `--time-bin` if GNU time is unavailable. Use `--output` to retain the
checked-in observation and write a new report elsewhere. The script will
download the four pinned inputs that are absent from the work directory;
already present inputs must match the size and SHA-256 in
[`../datasets/scale.json`](../datasets/scale.json). Allow about 1 GiB of
scratch outside the repository. The commands serialize against the other
large-study workers and use two Rayon threads and one Zstd CLI worker.

The two whole NASA ZIP sources are also in the corpus manifest:

```bash
python3 scripts/fetch-corpus.py --check --set nasa-tmr-3d-bump-ugrid
```

## Full-medium transfer probe

With both pinned compressed prefixes already present, run the following
network-only probe. Use a new destination directory for each run:

```bash
PYTHONDONTWRITEBYTECODE=1 python3 research/benchmarks/scale_ranges.py \
  ../talosci-corpus/scale ../talosci-corpus/scale/full-points-probe
```

The probe requests four adjacent 16 MiB ranges per S3 object, starting
immediately after the existing 94 MiB prefixes. It opens eight transfers,
checks the expected HTTP 206 range, ETag and length, and retries a failed
range once without fetching successful ranges again. `probe.json`
records aggregate wall-clock throughput using complete verified ranges
and hashes each contiguous compressed extent in byte order. Those are
prefix identities, not full archive digests. The measured probe delivered
128 MiB in 149.676 s (0.855 MiB/s); the observed gzip ratio put the
remaining transfer near 99 minutes at that rate. The complete members
were not fetched. The probe report is pinned in
[`../datasets/scale.json`](../datasets/scale.json).

## Input boundaries

- **AutoCFD5 medium, baseline → deflector, deterministic label prefix.**
  Two HTTP `Range: bytes=0-98566143` requests with the pinned S3 `If-Match`
  fetch 94 MiB per source. The gzip streams are deliberately incomplete.
  The `points` members occur immediately after small case headers and
  dictionaries; only the requested coordinate bytes are used. Each tested
  file retains the first 4,194,304 serialized XYZ rows, bit for bit and in
  source label order, with a new count, a canonical binary OpenFOAM
  `points` header and the `)\n` trailer. These are prefixes of the original
  coordinate streams, with no permutation or synthetic edits. They are not
  spatially representative samples. The complete tarballs, complete
  `points` members and full `polyMesh` directories were not tested.
- **NASA TMR 3D Bump-in-channel, two nested hexahedral grid levels.**
  ZIP CRC is checked while extracting each entire `.b8.ugrid` member.
  The runner validates the seven big-endian `uint32` counts and file
  length, copies all packed XYZ triples starting at offset 28, reverses
  the byte order of each IEEE binary64 word, and adds the same `points`
  framing as above. It verifies the coordinate transform by independently
  reversing each derived word and hashing the entire original coordinate
  block. No rounding, remeshing, connectivity, or solver fields enter the
  derived points benchmark. The nested grids describe one geometry at two
  resolutions; they do not represent design revisions. A separate raw
  benchmark uses the complete unmodified UGRID members including
  connectivity, with FastCDC and Zstd only.

## Representations and verification

Each method actually writes and decodes its representation; the runner
compares restored length and independent SHA-256 with the input. All methods
in a result row use identical byte targets.

- **Native points:** `polymesh_points encode BASE TARGET PATCH PAIRING SCRATCH`
  and `polymesh_points decode BASE PATCH OUTPUT`. Count the complete
  `TLSPNT01` file. The intermediate reciprocal map is not a decoder input.
  A series with a Zstd-compressed base costs that base frame plus the patch.
- **Talos raw FastCDC + Zstd:** `study_cdc cdc-encode INPUT STORE`, base first,
  then target in the same store; `study_cdc cdc-decode STORE LAYOUT OUTPUT`.
  Count unique stored `.chk` frame lengths and the canonical `.json`
  layout separately. Target standalone frame bytes include any reused
  chunks; target marginal frame bytes count only hashes absent from the
  base. A two-version series costs base plus marginal frames and both
  layouts for these inputs. The reported bytes exclude other repository
  metadata and filesystem allocation.
- **Standalone Zstd-3:** `zstd -q -T1 -3 INPUT -o FRAME` and
  `zstd -qd FRAME -o OUTPUT`, with independent frames for base and target.
  Target marginal bytes equal the complete standalone target frame.
- **Standalone shuffled Zstd-3 (points only):** `study_cdc shuffle-encode
  INPUT FRAME` and `study_cdc shuffle-decode FRAME OUTPUT`. Each file
  independently reorders the 24 coordinate byte lanes within each block
  before compression; no previous coordinates are used. Count each
  complete `TLSBSH01` frame.
- **Same-label XOR + shuffled Zstd-3 (points only):** `study_cdc xor-encode
  BASE TARGET PATCH` and `study_cdc xor-decode BASE PATCH OUTPUT`. XOR each
  target coordinate word with the base word at the same point label and
  axis. Beyond the base count, XOR with zero (preserve the target words);
  base rows past the end of the target are unused. The existing byte
  shuffle and level-3 frames then encode those residuals. Count the complete
  `TLSXOR01` patch, including the base identity. The medium prefix lengths
  are equal, so all rows overlap; for NASA only the first 32,841 target
  labels overlap and 210,888 target rows have the zero predictor.

[`../results/scale.json`](../results/scale.json) records one trial per
method, executable and input identities, complete native and XOR patch
sizes, the FastCDC per-version frames and layouts, and standalone frame
sizes. The XOR follow-up reproduced all previously reported byte counts
and artifact hashes. CPU performance was not evaluated; optional GNU
time RSS is per invocation and varied between runs.
