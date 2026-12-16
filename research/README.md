# Lossless Geometry-Aware Delta Compression for Version Control of Computational Meshes

Tanmay Sheoran · 16 December 2026 · [Technical paper](https://lackofabetter.work/technical-papers/geometry-aware-delta-compression/)

## Reading the data

| Path | Scope |
| --- | --- |
| `datasets/inputs.json` | Windsor source hash, random seed and exact generated file identities |
| `results/baselines.json` | Six independent codecs/settings and two binary delta tools on four targets, plus compressed bases |
| `results/geometry.json` | Native points codec, FastCDC, shuffle and same-index XOR on nine targets |
| `results/series.json` | Eight reordered point targets with a growing fraction of perturbed coordinates |
| `results/drivaer.json` | Prior single-run native repository, connectivity and prototype measurements, transcribed from the original logs and [corpus notes](../corpus/README.md) |
| `results/full.json` | New per-file Zstd-3 snapshot lengths, SHA-256 checks of both meshes and retained prototype patch, and independent verification of the existing decoded directory |

Values in `bytes` are complete file or patch lengths. The small FastCDC test includes the canonical target layout. Figure 1 instead compares **framed chunks only** for the two native repository paths. Never add the standalone topology/points breakdown to the repository result. The standalone prototype uses an earlier points format. A full-size `bsdiff` or `xdelta3` comparison was not performed. The native timings are prior measurements, not repetitions of the new small-file trials.

## Setup

The download is an overlay, not a standalone copy of TalosCI. Unpack `experiments.zip` at the root of a fresh checkout of [TalosCI e933584](https://github.com/tanmaysheoran/talosci/tree/e933584) to add `research/` and `crates/talos-core/examples/study_cdc.rs`. If those files are already present, use them directly. Commands below run from the TalosCI root on Linux. The measured system used an Intel Core i5-8250U, 7.7 GiB RAM, Python 3.13.5, Rust release binaries, Zstd CLI 1.5.7 and GNU time. The JSON reports include compiler dependency versions or CLI paths, configurations and hashes.

```bash
uv venv --python 3.13
uv pip install numpy==2.5.5 matplotlib==3.11.2 pillow==12.2.0 scipy==1.18.1 pyarrow==26.0.1
mkdir -p /tmp/opencode
cargo build --locked --release -p talos-core --example polymesh_points --example study_cdc
```

The measured controls use tmpfs. Install the [baseline commands](benchmarks/baselines.md) before running. The general and [geometry](benchmarks/geometry.md) runners acquire the same exclusive lock; do not wrap them in another lock. Scratch data and original meshes are not part of this archive. Running the commands again writes a new set of results; keep the original archive for comparison.

## Windsor point controls

Download the [AutoCFD2 Case 1a high-Re OpenFOAM archive](https://autocfd2.s3-eu-west-1.amazonaws.com/test-cases/case1/grids/wW1A_WMRANS.OpenFOAM.tar.gz) and extract it. Set `WINDSOR` to the extracted `wW1A_WMRANS/constant/polyMesh/points` file. The generator samples 131,072 rows without replacement in original label order. The 1–100% permutations each cycle a nested subset of the locally edited rows. The unrelated target uses the unedited sample bounds.

```bash
study=/tmp/opencode/mesh-study
.venv/bin/python research/benchmarks/inputs.py "$WINDSOR" "$study"
cmp research/datasets/inputs.json "$study/inputs.json"
.venv/bin/python research/benchmarks/baselines.py "$study"
.venv/bin/python research/benchmarks/geometry.py "$study"
.venv/bin/python research/benchmarks/series.py "$study/base/points" research/results/series.json
```

Use `--time-bin /tmp/opencode/mesh-study-tools/usr/bin/time` with `geometry.py` if using the local Debian packages instead of system GNU time. All three timed trials per target must decode to the exact original bytes. The series uses a different fixed permutation and nested noise sets. It counts one base plus each complete anchored stream without repository deduplication. There are no timing claims for the series.

## DrivAer full mesh

Download [AutoCFD5 Case 2](https://autocfd.org/case2/) coarse OpenFOAM meshes 2a and 2b. Follow [the full directory recipe](../corpus/README.md#full-polymesh-directory-delta) for extraction and standalone encoding/decoding, including disk requirements. Use its `base_mesh`, `target_mesh` and `work` variables:

```bash
.venv/bin/python research/benchmarks/full.py "$base_mesh" "$target_mesh" "$work/patch" "$work/restored" research/results/full.json
.venv/bin/python scripts/pair-polymesh-points.py "$base_mesh/points" "$target_mesh/points" "$work/map.u32" --workers 8
.venv/bin/python research/benchmarks/project.py "$target_mesh/points" "$work/map.u32" research/figures/drivaer.webp
```

For the native frame counts and clean checkout repeat [the VCS benchmark](../corpus/README.md#native-vcs-benchmark) with eight Rayon workers. Compare the stdout counters to `drivaer.json`; the file records historical observations and is not overwritten. The standalone topology encoder prints the byte breakdown. The side projection uses 340 pixels per metre, a fixed lateral crop, and logarithmic density scaling per pixel. Orange is the unpaired point layer, not a physical displacement or uncertainty map.

## Figures

```bash
MPLBACKEND=Agg .venv/bin/python research/figures.py research/figures
```

This checks shared input identities and completed runs, then generates the six quantitative SVGs from the supplied JSON. Figure 2 is the mesh projection above. Figure 3 is a schematic. The paper uses decimal GB/MB/kB for storage and binary GiB/MiB for memory. Source meshes remain available from the workshops under their respective terms.
