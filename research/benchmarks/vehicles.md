# Vehicle model storage benchmarks

Run from the TalosCI repository root on Linux. The recorded engine checkout is `a494cc94f2053bb89190b0e0bff29477f6b39b68bb5a8a18d8cd7a7894f9f1d6`. Use the [study setup](../README.md#setup) to create `.venv`; have Git, curl, Zstandard CLI, and `flock` on `PATH`. The benchmark hard-links model files into temporary checkout workspaces, so keep inputs and scratch on one filesystem. Allow about 5 GiB for source data (including the Git pack) and working space, plus the TalosCI build, and 2 GiB of process memory.

Read [Ludemann Engineering's custom Attribution-ShareAlike International Public License v1.0](https://github.com/LudemannEngineering/Formula-1000-Race-Car/blob/a5422d3245f94f233e1818a9e88a6414ee5547ee/LICENSE.txt) before acquiring the Formula 1000 inputs.

```bash
source .venv/bin/activate
uv pip install maturin==1.16.0
maturin develop --release --locked --uv
cargo build --release --locked -p talos-core --example study_cdc
mkdir -p /tmp/opencode
vehicles=../talosci-corpus/vehicles
mkdir -p "$vehicles"
GIT_LFS_SKIP_SMUDGE=1 git clone --no-checkout \
  https://github.com/LudemannEngineering/Formula-1000-Race-Car.git \
  "$vehicles/formula-history"
python research/benchmarks/vehicles.py "$vehicles" --prepare
(
  ulimit -v 2097152
  RAYON_NUM_THREADS=2 flock /tmp/opencode/talos-large-study.lock \
    python research/benchmarks/vehicles.py "$vehicles" --output "$vehicles/reproduced.json"
)
```

Skip the clone if `formula-history` already contains the two pinned commits. The runner streams `git archive` locally from those exact commits, rather than fetching GitHub-generated tarballs. [The dataset](../datasets/vehicles.json) pins the selected part, assembly, block, and STEP members by SHA-256 and length. The `Body_CFD_Devel_4.STEP` member is read byte-for-byte from the publisher's ZIP in the target Git tree. Preparation hard-links verified identical Formula members across newly extracted snapshots. Existing geometry inputs are checked against the dataset before use; `--case` (repeatable) selects a subset.

The PERRINN Unity inputs are two FBX files and two corresponding Blender project files per pinned commit of the published fork. The separate AirShaper STL comes from the public **3D Model** link. `--prepare` resolves that link for each bounded HTTP range, verifies the combined file's SHA-256 and length, and uses the verified copy thereafter. The [corpus manifest](../../corpus/manifest.json) also lists those public inputs and the whole Formula STEP ZIP. The ZIP can be obtained without a second download by extracting the exact Git blob from the pinned clone:

```bash
mkdir -p "$vehicles/archives"
(
  set -C
  git -C "$vehicles/formula-history" show \
    a5422d3245f94f233e1818a9e88a6414ee5547ee:STEP/Body/Body_CFD_Devel_4.zip \
    > "$vehicles/archives/Body_CFD_Devel_4.zip"
)
python scripts/fetch-corpus.py --dir "$(dirname "$vehicles")" --check \
  --set formula-1000-cad --set perrinn-424-unity-v2 --set perrinn-424-airshaper-geometry
```

The `formula-1000-cad` corpus check covers the whole ZIP; `--prepare` checks every benchmark member. Keep source model files outside the repository under the publishers' terms.

For pairs the runner uses an empty offline Talos repository for the fresh target and a second empty repository for base→target. It removes workspace model files before every forced checkout and compares the restored path set, byte lengths, and SHA-256. The large STL instead uses the release `study_cdc` example: its native CAS stores the same raw-cdc frame and layout formats without the VCS ingest path's additional STL semantic metadata calculation. It decodes into an empty directory and the runner performs the same file identity checks.

Independent Zstd-3 compresses each complete target file, checks its decoded bytes, and sums the frame lengths. CAS chunk byte counts include Talos's one-byte per-chunk frame tag. Layout object JSON is counted separately; artifact, tree and snapshot objects, refs, SQLite, filesystem allocation, and the worktree are outside the storage totals. Byte counters are deterministic for the recorded versions; the result file header also records the Talos checkout and Python/Zstd CLI versions. No elapsed-time measurements are used.

With the recorded checkout, TalosCI 0.1.0, Python 3.13.5 and Zstd CLI
1.5.7, compare the full reports with `cmp research/results/vehicles.json
"$vehicles/reproduced.json"`. For a later checkout, compare the
measurement records separately so that a different checkout ID does
not cause a false mismatch:

```bash
python - "$vehicles/reproduced.json" <<'PY'
import json
from pathlib import Path
import sys

expected = json.loads(Path("research/results/vehicles.json").read_text())
actual = json.loads(Path(sys.argv[1]).read_text())
if actual["results"] != expected["results"]:
    raise SystemExit("Vehicle measurements differ; check the recorded toolchain and codec versions.")
print("Vehicle measurement records match.")
PY
```
