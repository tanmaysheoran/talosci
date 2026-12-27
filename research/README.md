# What should the GPU send back?

Tanmay Sheoran · 28 December 2026 · [Full paper](https://lackofabetter.work/technical-papers/gpu-stl/) · [Interactive timings](https://talosci.com/research/gpu-stl/) · [STL benchmark and recorded trials](benchmarks/gpu_grouping/README.md)

The [STL revision experiment](benchmarks/gpu_grouping/README.md#revision-histories) compares four CPU paths, CUDA and Vulkan. It starts with surface files in memory. The OpenFOAM experiment below measures repository operations on volume meshes.

## CUDA Acceleration for Lossless OpenFOAM Mesh Versioning

Tanmay Sheoran · 19 December 2026 · Technical paper v6 · [Full paper](https://lackofabetter.work/technical-papers/openfoam-cuda/) · [Interactive timings](https://talosci.com/research/openfoam-cuda/) · [Release](https://github.com/tanmaysheoran/talosci/releases/tag/research-v6)

## Reproduce v6

Start from `research-v6` (engine commit `264706135206bb7ec633789e611d32cf49970ad1db5b1cbe74db419a72dda4df`).
Install the [Colab CLI and authenticate](#compare-add-and-restore-on-a-colab-cpu).
From the repository root, run:

```bash
COLAB_AUTH=adc COLAB_GPU=T4 bash research/benchmarks/colab_gpu.sh --polymesh > trial.json
```

The [protocol and stage timings](#native-openfoam-benchmark) cover the two
repository trials and three standalone point trials. The
[reference result](results/polymesh-topology-t4.json) records the VM, source
archive and CUDA library SHA-256 digests, layout IDs, dispatch counts and
inclusive wall times. Compare identities, not elapsed times or ZIP timestamps,
when reproducing the experiment. The launcher requests a disposable GPU VM;
the [roadmap](ROADMAP.md#drivaer-topology-experiments) lists follow-up tests.

## Lossless UGRID Compression: The Cost of Cell Order

Tanmay Sheoran · 17 December 2026 · Technical paper v5 · [Read the paper](https://lackofabetter.work/technical-papers/lossless-ugrid/) · [Interactive summary](https://talosci.com/research/lossless-ugrid/) · [Research roadmap](ROADMAP.md)

V5 measures complete NASA grids with no parent mesh. Shuffling only the 225,280 hexahedron records of the finer input increased the native representation from **754,500 to 1,380,546 framed bytes**. All 626,046 extra bytes came from the reordered section. Each decoder had to restore the exact ordering it received.

## Reproduce v5

Use the [research-v5 release](https://github.com/tanmaysheoran/talosci/releases/tag/research-v5) of TalosCI. Engine source: `94bdfe2facb8c6b1d155e2b6db1f51671f3f3ee81505d99ea470d698bf116577`. The companion ZIP contains the research files for this release. Use it at the root of that checkout if needed. Original models are obtained separately.

On Linux with Rust, uv and Python 3.13, from the repository root:

```bash
uv venv --python 3.13
source .venv/bin/activate
uv pip install maturin==1.16.0 numpy==2.5.5 pillow==12.2.0
maturin develop --release --locked --uv
mkdir -p /tmp/opencode
python scripts/fetch-corpus.py --set nasa-tmr-3d-bump-ugrid
RAYON_NUM_THREADS=4 python research/benchmarks/ugrid.py ../talosci-corpus /tmp/opencode/ugrid.json
python research/ugrid_figures.py ../talosci-corpus /tmp/opencode/v5-figures
```

`ugrid.py` checks the original SHA-256 digests, counts transitions in the hexahedron section and shuffles whole 32-byte records with seed `20261217`. It verifies each checkout after GC and checks that worker counts preserve layout and frame identities on the published fine grid. Use `--scratch` for an existing alternative directory. The reference thread trials used tmpfs. Compiler or Zstd changes may alter frame identities; compare like builds. `ugrid_figures.py` uses published measurements and reads the fine grid to draw the cover and cell-order plot.

### Compare add and restore on a Colab CPU

From the repository root, use the [Colab CLI](https://github.com/googlecolab/google-colab-cli)
with Google Application Default Credentials that include the `colaboratory`
and `userinfo.email` scopes. For browser sign-in instead, omit `--auth=adc`
from both commands.

```bash
uv tool install google-colab-cli
colab --auth=adc sessions
colab --auth=adc run -s talos-ugrid --timeout 900 research/benchmarks/colab_ugrid.py > colab-ugrid.json
```

The temporary VM builds the public `research-v5` tag, fetches both NASA grids
and runs `ugrid.py` on VM-local storage. `colab run` releases the VM on exit.
`fine_grid_median_ms` compares one and four Rayon workers (three trials each).
`restore` measures checkout after garbage collection. `setup_seconds` reports the
clone, dataset download and build separately. The medians exclude VM startup,
setup and independent byte verification. The CLI sends only the runner script;
this measures CPU scaling for data already on the VM.

In [one CPU runtime with two logical CPUs available](results/colab-ugrid.json),
setup took 348 seconds. On the 13.8 MB fine grid, four workers reduced the
median `ugrid-v1` add time from 222.1 to 184.9 ms. Restore took 80.3 and
81.5 ms respectively. All 18 trials across both grids and codecs restored the
original bytes and matched the local v5 layout and frame hashes. These timings
describe this VM and its storage, not an end-to-end speedup for local files.

### Experimental CUDA add and restore

To compare the same Rust build on CPU and GPU in one Colab T4 runtime, run
from the repository root with `git`, `zip` and the Colab CLI installed:

```bash
bash research/benchmarks/colab_gpu.sh > colab-gpu.json
```

The launcher uses ADC (`COLAB_AUTH=oauth2` selects browser sign-in) and requests
a T4 by default (`COLAB_GPU=A100` requests an A100). It uploads
a source snapshot of the working tree, including local edits to the codec,
builds the CUDA library and Rust extension on the VM, fetches the public NASA
grids, and releases the session on exit. Before timing, a NumPy reference
checks both byte orders, every record width, wrapping differences, partial
blocks and invalid vertex IDs. The benchmark includes transfers to and from
the GPU and measures the repository's `add` and `checkout` calls.

**[Tesla T4 results](results/ugrid-t4.json)** — median of three warm trials on
one VM with two logical CPUs and four Rayon workers. All 16 repository trials
used fresh stores and restored the input byte for byte. CPU and CUDA produced
identical layout and frame hashes for each input. The GPU runs logged 1,064
successful encode calls and 1,064 decode calls, including mesh verification.

| Input | CPU add | T4 add | CPU restore | T4 restore |
| --- | ---: | ---: | ---: | ---: |
| NASA fine, 13.8 MB | 139.7 ms | 120.7 ms | 70.7 ms | 60.2 ms |
| Synthetic, 121.9 MB | 975.8 ms | 684.7 ms | 771.2 ms | 704.1 ms |

The synthetic case repeats the NASA hexahedra 16 times, rotating each copy
by a different number of records. It stresses integer transforms rather than
representing a second independent mesh. CUDA setup is included in the first
add per process: on the smaller grid that call took 419.0 ms on GPU versus
149.9 ms on CPU. Separate CLI invocations pay startup again. Checkout followed
add in the same process. These comparisons exclude VM provisioning, the
291-second build and setup, and network transfer of user files.

#### Larger inputs

```bash
bash research/benchmarks/colab_gpu.sh --large > colab-gpu-large.json
```

The [larger T4 run](results/ugrid-t4-large.json) used both complete
[NASA 33×353×161 UGRID meshes](https://tmbwg.github.io/turbmodels/bump3d_grids.html)
and all 73,330,446 XYZ triples from the AutoCFD5 DrivAer 2b coarse grid.
The runner checks the original OpenFOAM `points` member against its published
SHA-256, then stores the unchanged little-endian coordinate bytes behind a
28-byte UGRID header. This measures **coordinates only**. It excludes faces,
cell ownership, boundary data and matching against 2a. The seven-file
[OpenFOAM benchmark](#drivaer-full-mesh) uses a different CPU codec.

| Input | CPU add | T4 add | CPU restore | T4 restore |
| --- | ---: | ---: | ---: | ---: |
| NASA hexahedra, 105.6 MB | 1.109 s | 0.875 s | 0.666 s | 0.566 s |
| NASA tetrahedra, 222.7 MB | 1.750 s | 1.390 s | 1.147 s | 1.194 s |
| DrivAer 2b XYZ only, 1.76 GB | 31.472 s | 29.619 s | 12.251 s | 9.132 s |

Each row compares three warm trials per backend on the same two-vCPU VM,
CPU first. One initial trial per process is recorded separately. All 24
round trips matched every input byte and the stored layout and frame hashes
agreed across backends. The trace counted 31,920 CUDA block operations with
no fallback. GPU restore times on DrivAer ranged from 7.33 to 12.99 seconds,
so the median reduction of 25.5% needs more trials to establish repeatability.

The [original-format CPU checks](results/large-models-cpu.json) ran once each
on the local i5-8250U. They use separate codecs from UGRID. The full DrivAer
2b revision used 1,344,648,290 new framed bytes over 2a. All seven files
matched after GC and clean checkout. The 167.1 s base add and 26.6 s independent
comparison are outside the target times below.

| Original input | Codec | Add | Restore |
| --- | --- | ---: | ---: |
| DrivAer 2b over 2a, 7.60 GB | OpenFOAM delta + raw CDC | 805.71 s | 329.69 s |
| PERRINN AirShaper STL, 860 MB | Raw CDC | 12.50 s | 15.15 s |
| Formula 1000 SolidWorks revision, 441 files, 663 MB | Raw CDC | 10.06 s | 15.54 s |

#### Native OpenFOAM benchmark

```bash
bash research/benchmarks/colab_gpu.sh --polymesh > colab-polymesh.json
```

This run downloads both public AutoCFD5 coarse archives on the VM. Allow at
least 48 GiB of free disk. The runner validates the 14 input files against
[the original inventory](results/full.json) and benchmarks the
full seven-file `polymesh-delta-v1` repository workflow and the standalone
point patch on CUDA then CPU. The repository comparison uses the saved `compute.gpu`
setting. It requires identical point patches, the published reciprocal vertex
map, matching target layouts and byte-exact recovery after GC. Trace checks
reject silent CPU fallback.

**[Points and topology on a T4](results/polymesh-topology-t4.json)** — one
CUDA trial followed by one CPU trial in fresh repositories on the same VM
(two logical CPUs, four Rayon workers). Timings include device transfers,
CPU verification on add and file writes. Base ingestion, commits, GC and the
independent file comparison are separate. Rows below the two totals are
selected stages, not additional costs.

| Operation | CPU | CUDA enabled |
| --- | ---: | ---: |
| Full 7.60 GB target add | 886.717 s | 653.811 s |
| Clean checkout after GC | 289.404 s | 247.670 s |
| Add: point patch | 180.18 s | 131.12 s |
| Add: face matching | 202.58 s | 71.58 s |
| Add: topology payload encoding | 119.77 s | 76.99 s |
| Add: independent CPU topology trial | 118.50 s | 117.83 s |
| Checkout: prepare GPU replay | <0.01 s | 16.85 s |
| Checkout: replay inside payload decode | 74.37 s | 3.71 s |
| Checkout: rebuild base and patch streams | 86.29 s | 87.68 s |
| Peak process RSS | 6.16 GiB | 6.38 GiB |
| Sampled peak extra disk | 21.18 GiB | 18.04 GiB |

Add took 26.3% less time and checkout 14.4% less. Both restored all
7,598,894,369 bytes and reproduced the seven reference layout IDs,
1,344,648,290 new framed bytes and 2,285,564 new layout bytes. CUDA dispatched
one quad match, 3,174 replay blocks, 280 forward, 276 reverse and 280 point
decode batches without fallback. Repeat in alternating order before drawing
conclusions about typical speedup.

Standalone point encode/decode times were 157.877/14.448 s on CPU,
120.375/15.626 s with CUDA predictor IDs and 110.115/23.141 s with full
residual transfer. All matched the reference pairing and patch. Returning 5
instead of 53 bytes per point reduced traffic, but did not improve encode time
in this run. The transfer setting only affects encoding.

**[Point acceleration only](results/polymesh-t4.json)** — one run per backend
on the same Colab T4 VM (two logical CPUs, four Rayon workers). The standalone
point timings and the repository timings are separate measurements, not
additive phases.

| Operation | CPU | CUDA enabled | Time reduction |
| --- | ---: | ---: | ---: |
| Points encode + reciprocal pairing | 158.933 s | 98.005 s | 38.3% |
| Points decode | 15.816 s | 11.487 s | 27.4% |
| Full 7.60 GB target add over 2a | 833.800 s | 806.861 s | 3.2% |
| Full clean checkout after GC | 287.699 s | 287.126 s | 0.2% |

The point stage benefited most. The 0.57 s difference on full checkout is
too small to claim a repeatable improvement. CPU and CUDA produced identical
896,982,270-byte point patches and reciprocal maps. All seven layout hashes
also matched the [local eight-worker CPU run](results/polymesh-parallel-cpu.json).
The full CUDA run dispatched 280 forward, 276 reverse and 280 decode batches
and restored all seven files byte for byte.

The GPU walks the same balanced spatial trees as Rust using binary64. The
default forward transfer now returns only predictor IDs and tie flags. The CPU
checks the IDs, rechecks ambiguous reverse hits and builds residuals while
packing label deltas. The benchmark also runs the full-transfer path
(`TALOS_POLYMESH_GPU_RESIDUALS=1`), checking both downloaded residuals.

The topology backend indexes complete quadrilateral cycles on the GPU. Hash
collisions require exact cycle comparison. Duplicate keys on either side stay
literal. The matcher returns rotation and winding codes for reuse during add;
the CPU processes other polygon sizes. A CPU trial decode checks every new
patch. During checkout the base topology stays on the device, with four
independent streams for blocks of up to 65,536 faces. A segmented prefix scan
reconstructs the owner and neighbour predictions, including resets. The CPU
writes the blocks in order and checks file identities before publication.
If allocation fails, matching and reconstruction can each fall back to CPU.

#### Local topology profile

The [stage counters](results/polymesh-profile.json) cover two local eight-worker
CPU runs on the 7.7 GiB i5-8250U workstation. Both restored all 7,598,894,369
bytes after GC, reproduced all seven layout IDs from the previous native run,
and stored 1,344,648,290 new framed bytes. These are different runs from Colab.

| Non-overlapping stages in the baseline run | Seconds | Share of operation |
| --- | ---: | ---: |
| Add: face partition and matching | 194.70 | 25.9% |
| Add: materialize base points and topology from chunks | 126.31 | 16.8% |
| Add: encode topology payload | 113.18 | 15.1% |
| Add: trial topology reconstruction and verification | 74.82 | 10.0% |
| Add: point patch with matching | 72.68 | 9.7% |
| Checkout: reconstruct topology payload | 138.52 | 39.0% |
| Checkout: materialize base and patch streams | 131.81 | 37.1% |
| Checkout: reconstruct points | 35.40 | 10.0% |

The expensive work inside face matching was processing both input meshes into
scratch buckets (148.3 s, 9.15 GiB of block writes). Sorting took 15.4 s.
Topology prediction took 107.8 s compared with 5.4 s packing and writing the
residual frames. On checkout, replay took 117.6 s of the 138.5 s payload total
and incurred 62,796 major faults. [GPU experiment priorities](ROADMAP.md#drivaer-topology-experiments)
follow these measurements.

**Rustix experiment.** On Linux, `polymesh-readahead` requests the next batch
of face offsets and labels with `POSIX_FADV_WILLNEED` during partition and
target prediction. Canonicalization faults fell from 14,881 to 3,567, yet that
stage took 138.50 vs 138.20 s. Full add took 751.61 vs 753.50 s. The hint
remains opt-in. It does not run on checkout; the observed 355.03 vs 334.83 s
checkout times are not evidence for a restore speedup. One run per setting,
baseline first, uncontrolled filesystem caches.

To reproduce, use the [extracted input paths](../corpus/README.md#native-vcs-benchmark)
and disk-backed scratch on the same filesystem with at least 25 GiB free:

```bash
for features in profile-polymesh profile-polymesh,polymesh-readahead; do
  RAYON_NUM_THREADS=8 TALOS_POLYMESH_CUDA='' TMPDIR="$root" \
    cargo run --locked --release -p talos-core --features "$features" \
    --example polymesh_vcs_bench -- "$base_mesh" "$target_mesh" "$root" \
    > "drivaer-$features.log"
done
```

Use a CPU-only config for the comparison. Lines starting with `profile ` carry
JSON grouped by operation. `add.*` and `restore.*` are outer stages. Nested
groups are inclusive: for example `decode_payload.*` breaks down `decode.payload`
inside either the add trial or checkout. Do not sum across levels. Linux CPU
times and 512-byte block counters use process-wide `getrusage`, including
concurrent workers and any overlapping prefetch. They are not logical file sizes.
The default build has no profiling calls to the OS.

#### Local CUDA setup

For normal use, [enable the saved GPU preference](../README.md#gpu-acceleration).
To test a custom UGRID backend locally on Linux with an NVIDIA GPU and CUDA
Toolkit (NumPy is needed for the verification script):

```bash
mkdir -p target
nvcc -O3 -std=c++17 -arch=native --shared -Xcompiler -fPIC \
  crates/talos-core/cuda/ugrid.cu -o target/libtalos_ugrid.so
export TALOS_UGRID_CUDA="$PWD/target/libtalos_ugrid.so"
python research/benchmarks/check_ugrid_cuda.py "$TALOS_UGRID_CUDA"
```

Use a Talos build from this branch and enable `ugrid = true` under `[codec]`
in `.talos/config.toml` for new adds. Set `TALOS_UGRID_CUDA_TRACE=1` to see
dispatch on stderr. These variables are read once per process. A missing
library or a reported CUDA failure falls back to CPU for that block. A wrong
restored content hash aborts publication. Unset `TALOS_UGRID_CUDA` to use
the CPU. Both paths use the existing `ugrid-v1` format.
The GPU transforms the coordinate bytes and
integer columns; the CPU handles compression, hashing and file publication.

### Evidence

| Evidence | What it contains |
| --- | --- |
| [UGRID breakdown](results/ugrid.json) | Original and shuffled digests, per-section frame bytes, layouts and repeat trials. Count each unique frame at its first reference. |
| [Model recheck](results/model-check.json) | Nine verified targets, 43 additional format checks, 108 Windsor controls and the original one/four-worker series used for the paper. |
| [Next experiments](ROADMAP.md) | Profiling, bounded memory, GPU feasibility, exact CPU fallback and wider mesh coverage. |

The comparison counts fresh framed chunks with or without the canonical layout. The CPU implementation shuffles raw XYZ bytes and stores modular column differences for integer sections. The permutation changes the input order; the encoder preserves that order. The study uses two related grids and one permutation per resolution.

## Earlier study: geometry-aware delta (v4)

[Technical paper, 16 December 2026](https://lackofabetter.work/technical-papers/geometry-aware-delta-compression/). The earlier observations below include the v2 mesh and vehicle extensions and v3 write and restore trials. Use the v4 setup only to reproduce that release.

## Reading the data

| Path | Scope |
| --- | --- |
| [Windsor inputs](datasets/inputs.json) | Source hash, seed and generated file identities |
| [Baseline results](results/baselines.json) | Six independent codecs/settings and two binary delta tools on four targets, plus compressed bases |
| [Point results](results/geometry.json) | Geometry-aware delta, FastCDC, Shuffle + Zstd-3 and Index XOR on nine Windsor targets |
| [Series results](results/series.json) | Eight reordered point targets with a growing fraction of perturbed coordinates |
| [Coarse DrivAer results](results/drivaer.json) | Historical native repository, connectivity and standalone prototype measurements from the original logs and [corpus notes](../corpus/README.md) |
| [Coarse full-file results](results/full.json) | Per-file Zstd-3 lengths and SHA-256 checks of both meshes, the retained prototype patch and the restored directory |
| [Scale inputs](datasets/scale.json) · [results](results/scale.json) · [recipe](benchmarks/scale.md) | Medium DrivAer prefixes and all coordinates from two NASA TMR grids, plus complete UGRID raw controls |
| [Vehicle inputs](datasets/vehicles.json) · [results](results/vehicles.json) · [recipe](benchmarks/vehicles.md) | Formula 1000 SolidWorks and STEP, PERRINN 424 Unity model files, and a separate PERRINN STL |
| [Workflow trials](results/workflows.json) · [runner](benchmarks/workflows.py) | Three timings per extension target, with independent verification and a check against the recorded storage cost |

## Storage figures and limits

**Geometry-aware delta** is the name for prediction from a base mesh with exact corrections. The full OpenFOAM comparison includes coordinates and connectivity; the other three comparisons cover coordinates only. The implementation identifiers remain `polymesh-delta-v1` for the repository layout and `polymesh_points` for the point benchmark. The separate STL codec `mesh-cells-v1` deduplicates spatial cells.

**FastCDC** refers to TalosCI’s `raw-cdc` storage path, which reuses chunks and applies Zstd-3 when worthwhile. **Zstd-3** alone denotes an independent snapshot per file. The five file storage comparisons measure these two paths. The two charts and the web interface use the same groups and method names from [`comparisons.py`](comparisons.py).

- **Fresh** means the target alone in an empty store; **marginal** means newly written bytes with the base already available. Report complete patch or independent frame lengths separately from Talos framed chunks and layout JSON. Repository databases, other metadata and filesystem allocation are outside these comparisons. Add the independently compressed base only when computing a two-version total.
- The complete coarse DrivAer mesh (73,330,446 target points) remains the largest full-mesh codec round trip: all seven files and 7,598,894,369 bytes matched. Figure 1 compares **new framed chunks only**: 1,344,648,290 with Geometry-aware delta vs. 4,275,757,831 with FastCDC when the base is present. The standalone prototype uses an earlier format; its size breakdown is a separate measurement. The Windsor FastCDC control includes the target layout.
- The medium DrivAer target declares **136,129,167** points, 1.86× the coarse target. The tested first 4,194,304 rows cover **3.08%** of the target. Each input uses 94 MiB of a public S3 archive, with pinned range and coordinate hashes. Geometry-aware delta used 56.81 MB, 22.98% fewer bytes than Shuffle + Zstd-3. No full-medium size or savings were inferred.
- The [NASA TMR 3D Bump-in-channel grids](https://tmbwg.github.io/turbmodels/bump3d_grids.html) test all **243,729** target coordinates across two published refinement levels. Geometry-aware delta used 481,656 bytes, 3.15% less than Shuffle + Zstd-3. Coordinates were repacked losslessly from UGRID; the complete original UGRID files were tested separately with FastCDC and Zstd-3. Refinement is a change in resolution of one geometry.
- On [Ludemann Engineering’s Formula 1000](https://github.com/LudemannEngineering/Formula-1000-Race-Car), Talos raw-cdc added **329.09 MB** of frames for the SolidWorks target with its base present, versus **556.23 MB** for the same target in a fresh store. The STEP publication expands an existing export set; it is measured separately. The [PERRINN 424](https://discover.perrinn.com/424/424-design) Unity pair has four model files per revision. Its separate **860.25 MB** AirShaper STL is one snapshot: fresh FastCDC frames used **387.23 MB** versus **383.21 MB** for independent Zstd-3. These are raw storage comparisons; the native OpenFOAM codec was used only for mesh points and topology experiments.

## Future work

Test Geometry-aware delta on full medium DrivAer meshes, including full-scale bsdiff and xdelta3 controls. Extend the comparison to native UGRID, VTK and Fluent connectivity, paired SolidWorks and STEP saves, and object-level changes in Blender and FBX. For PERRINN, obtain native CAD exports and a second STL revision and repeat under a bounded VCS memory budget. See the [experiment plan](https://lackofabetter.work/technical-papers/geometry-aware-delta-compression/#future-work).

## Setup

The download is an overlay, not a standalone copy of TalosCI. Unpack the v4 `experiments.zip` at the root of a **fresh** [TalosCI `a494cc9`](https://github.com/tanmaysheoran/talosci/tree/a494cc94f2053bb89190b0e0bff29477f6b39b68bb5a8a18d8cd7a7894f9f1d6) checkout, allowing it to replace the companion files in that clean tree. Use the files directly if they are already present in your checkout. The original companion used [`e933584`](https://github.com/tanmaysheoran/talosci/tree/e933584) as its engine overlay base; the v2 and v3 measurements use `a494cc9` with the extension scripts. Keep old and new timing observations separate. Commands run from the repository root on Linux.

```bash
uv venv --python 3.13
uv pip install --python .venv/bin/python \
  numpy==2.5.5 matplotlib==3.11.2 pillow==12.2.0 scipy==1.18.1 pyarrow==26.0.1
mkdir -p /tmp/opencode
cargo build --locked --release -p talos-core --example polymesh_points --example study_cdc
```

The recorded Linux host had an Intel Core i5-8250U and 7.7 GiB RAM; runs used Python 3.13.5, release Rust binaries and Zstd CLI 1.5.7. The result files record the applicable versions and configurations. Use separate result paths for reruns. Different host metadata, RSS and timings are expected; compare input identities and measurement records. Different compiler or codec versions can also change compressed bytes.

### Run the v2 extensions

- [Mesh scale recipe](benchmarks/scale.md): run the Python runner on `../talosci-corpus/scale`. Allow about **1 GiB** for the archived ranges, NASA ZIPs and scratch, excluding the Rust build. The runner checks the pinned S3 ETags and SHA-256 of the compressed prefixes, and verifies the NASA ZIPs, member identities and repacked coordinates. The optional concurrent download probe is separate from the codec cases.
- [Vehicle recipe](benchmarks/vehicles.md): allow about **5 GiB** for the Git history, model data and scratch plus the build, and **2 GiB** of process memory. Use the pinned Git commits and per-member SHA-256s rather than whole GitHub-generated archives. The [corpus manifest](../corpus/manifest.json) covers the complete Formula STEP ZIP, Unity files, AirShaper STL and NASA ZIPs; the benchmark recipes verify the exact files used.

### Repeat the v3 workflow timings

First prepare both extension datasets and build the release Python binding and examples using the recipes above. Keep the inputs and scratch on the same filesystem. No additional models are needed. The time trials use the existing verified inputs, a new temporary store or patch per trial, and a clean restore location.

```bash
RAYON_NUM_THREADS=2 flock /tmp/opencode/talos-large-study.lock \
  .venv/bin/python research/benchmarks/workflows.py ../talosci-corpus /tmp/opencode/workflows.json
```

The runner times three writes and three restores per target using the monotonic wall clock. The plotted rates divide the uncompressed target MB by each phase’s median seconds. Source preparation, independent SHA-256 and file-set verification, storage inventory and base ingest are outside those intervals. Filesystem caches are uncontrolled. These are workflow observations, not a head-to-head codec speed test:

- `repository`: time target `add` (excluding commit) and forced checkout after unlinking inputs. These are ordinary FastCDC revisions for SolidWorks, STEP and Unity.
- `points`: time native patch encoding including reciprocal pairing, and standalone decoding for the medium DrivAer prefix and NASA coordinates. The command timings include startup and I/O.
- `chunks`: time raw `study_cdc` encode and decode commands including startup and I/O. UGRID has a base; the STL is a single independent snapshot. These bypass VCS metadata generation.

Two rows in the chart come from earlier measurements: the coarse DrivAer VCS run (one observation, eight Rayon workers) and the fully reordered Windsor points trial (median of three, one worker, tmpfs). They were not rerun for v3. No solver fields are used. The data graphics use study results rather than visual estimates from the illustrations.

### Current codec and extension checks

The [17 December verification results](results/model-check.json) record all
nine target checks, 43 additional format round trips and a one-worker versus
four-worker comparison. On the complete NASA fine grid, `ugrid-v1` stored
754,500 framed bytes versus 3,701,590 for raw CDC in separate fresh stores.
Both restored the same 13,785,524 bytes. This is a reversible **single-grid**
transform, distinct from the point-pair experiment.

The historical tables above retain the original engines and measurements.
For a fresh check, rebuild the examples and Python extension from the same tree.
`workflows.py` now also compares original and reconstructed bytes in 1 MiB
windows outside the timed intervals. Use the Windsor and coarse DrivAer
recipes below for the two targets outside that seven-target runner.

```bash
cargo build --release --locked -p talos-core --example polymesh_points --example study_cdc --example polymesh_vcs_bench
maturin develop --release --locked --uv
RAYON_NUM_THREADS=4 python research/benchmarks/formats.py ../talosci-corpus /tmp/opencode/formats.json
```

`formats.py` uses the local [corpus manifest](../corpus/manifest.json).
It verifies the pinned inputs, opens single-model archives and checks the
actual model members in fresh offline repositories. It compares paths,
lengths, SHA-256 and every byte after commit, GC, `mesh verify` and clean
checkout. OpenFOAM directories are covered by their separate recipes.
Add `--format aflr3-ugrid` to compare only the two complete NASA grids.
Each gets both a forced raw run and an opt-in `ugrid-v1` run, including a
boundary preview. Sizes are fresh framed chunks, excluding layout JSON and
repository metadata. Neither encoding requires an older grid for this test.
The STL check forces raw storage with a 128 MiB inspection cutoff so the
full PERRINN file can also be tested through the VCS on an 8 GiB machine.

### Run the original controls

The measured Windsor controls use tmpfs. Install the [baseline commands](benchmarks/baselines.md) before running. The general and [geometry](benchmarks/geometry.md) runners acquire the same exclusive lock; do not wrap them in another lock.

## Windsor point controls

Download the [AutoCFD2 Case 1a high-Re OpenFOAM archive](https://autocfd2.s3-eu-west-1.amazonaws.com/test-cases/case1/grids/wW1A_WMRANS.OpenFOAM.tar.gz) and extract it. Set `WINDSOR` to the extracted `wW1A_WMRANS/constant/polyMesh/points` file. The generator samples 131,072 rows without replacement in original label order. The 1–100% permutations each cycle a nested subset of the locally edited rows. The unrelated target uses the unedited sample bounds.

```bash
study=/tmp/opencode/mesh-study
.venv/bin/python research/benchmarks/inputs.py "$WINDSOR" "$study"
cmp research/datasets/inputs.json "$study/inputs.json"
.venv/bin/python research/benchmarks/baselines.py "$study" --output "$study/baselines.json"
.venv/bin/python research/benchmarks/geometry.py "$study" --output "$study/geometry.json"
.venv/bin/python research/benchmarks/series.py "$study/base/points" "$study/series.json"
```

Use `--time-bin /tmp/opencode/mesh-study-tools/usr/bin/time` with `geometry.py` if using the local Debian packages instead of system GNU time. All three timed trials per target must decode to the exact original bytes. The series uses a different fixed permutation and nested noise sets. It counts one base plus each complete anchored stream without repository deduplication. There are no timing claims for the series.

## DrivAer full mesh

Download [AutoCFD5 Case 2](https://autocfd.org/case2/) coarse OpenFOAM meshes 2a and 2b. Follow [the full directory recipe](../corpus/README.md#full-polymesh-directory-delta) for extraction and standalone encoding/decoding, including disk requirements. Use its `base_mesh`, `target_mesh` and `work` variables:

```bash
.venv/bin/python research/benchmarks/full.py "$base_mesh" "$target_mesh" "$work/patch" "$work/restored" "$work/full.json"
.venv/bin/python scripts/pair-polymesh-points.py "$base_mesh/points" "$target_mesh/points" "$work/map.u32" --workers 8
.venv/bin/python research/benchmarks/project.py "$target_mesh/points" "$work/map.u32" research/figures/drivaer.webp
```

For the native frame counts and clean checkout repeat [the VCS benchmark](../corpus/README.md#native-vcs-benchmark) with eight Rayon workers. Compare the stdout counters to `drivaer.json`; the file records historical observations and is not overwritten. The standalone topology encoder prints the byte breakdown. The side projection uses 340 pixels per metre, a fixed lateral crop, and logarithmic density scaling per pixel. Orange is the unpaired point layer, not a physical displacement or uncertainty map.

## Figures

```bash
MPLBACKEND=Agg .venv/bin/python research/figures.py research/figures
python3 research/comparisons.py research/figures
```

The first command rebuilds the original six quantitative SVGs. The second checks input identities and verified measurements, then writes `comparison.svg`, `file-storage.svg`, `workflows.svg`, `throughput.svg` and `measurements.js` for the two static research pages. Figure 2 is the mesh projection above. Figure 3 is a schematic. The paper uses decimal GB/MB/kB for storage and binary GiB/MiB for memory.

The new illustrations are projections of the medium target prefix and reordered Windsor sample, sections through NASA’s finer grid, a cropped embedded `FrameSuspensionRear2.SLDASM` preview, a render of `ChassisTop.STEP`, and shaded views of the target PERRINN Car V2 body FBX and AirShaper STL. Images are for orientation; all storage and verification results use the files defined in the recipes. Ludemann Engineering’s [original design license](https://github.com/LudemannEngineering/Formula-1000-Race-Car/blob/a5422d3245f94f233e1818a9e88a6414ee5547ee/LICENSE.txt) applies to the Formula 1000 views. The archive contains no model binaries.
