# STL grouping on a GPU with zstd on the CPU

This standalone Rust benchmark compares four CPU paths, CUDA/CUB and
Vulkan/WGSL for lossless STL encoding. The ranked paths share one vertex
dictionary across all cells while encoding. They write the existing Talos
cell format. The experiment leaves Talos installations and stored files
unchanged.

[Read the paper](https://lackofabetter.work/technical-papers/gpu-stl/) · [Explore the 23 revision tests](https://talosci.com/research/gpu-stl/) · [Download the PDF](https://talosci.com/research/gpu-stl/paper.pdf)

The paper pins the experimental sources at `11130b3`. From the current
repository root, `python research/benchmarks/gpu_grouping/publication.py`
regenerates the three public CSVs from recorded trials without a GPU.
The [optional plugin builds](https://docs.talosci.com/handbook/compute/)
let the repository encoder use the rankers with its own validation, codec
gates and storage costs. Time that path separately.

## Revision histories

[The T4 history run](results/history-t4.json) verified 966 binary encodes
across 23 inputs, plus seven raw CPU restores of the original ASCII STL.
All restored the input bytes exactly. The host provided two logical Xeon
CPUs and two Rayon workers. The fastest CPU control was `cpu_rank` on
every input. Times below are warm medians in milliseconds.

| DrivAer surface | Current CPU | Best CPU | CUDA | Vulkan | CUDA vs best CPU | Vulkan vs best CPU | New frame bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| 2a baseline | 9,521.66 | 6,380.63 | 4,378.86 | 5,302.61 | 1.46× | 1.20× | 144,198,288 |
| 2b deflectors | 10,033.66 | 6,320.54 | 4,957.77 | 4,915.18 | 1.27× | 1.29× | 144,991,596 |

Each row sums six separately measured surface parts. Both GPUs reduced
the total for both cars. CUDA beat the best CPU in 32 of 36 paired
observations on 2a and 27 of 36 on 2b. Vulkan won 28 and 34, respectively.
The 43 ms gap between GPUs on 2b is small relative to trial variation:
CUDA took 974–1,641 ms on the notchback and underbody alone.

**The 2b export reused none of its 2,064 geometry cells.** Every frame
was new, bringing the two exports to 289,189,884 bytes. The two workshop
meshes differ across all six parts. Their storage behavior differs from
the controlled wing edits below.

| Wing | Current CPU | Best CPU | CUDA | Vulkan | Reused cells | New frame bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| 10° | 705.17 | 448.46 | 274.93 | 410.06 | 0/195 | 2,020,872 |
| 12° | 693.78 | 401.13 | 249.17 | 298.48 | 97/203 | 1,205,195 |
| 14° | 675.53 | 401.83 | 254.80 | 318.20 | 98/203 | 1,182,273 |
| 16° | 679.91 | 410.19 | 255.56 | 351.86 | 98/211 | 1,193,404 |
| Shuffle 16° | 721.42 | 473.60 | 297.81 | 316.30 | 211/211 | 2,933,561 |
| Restore 10° | 654.73 | 379.13 | 223.38 | 256.13 | 195/195 | 0 |

The six revisions used 8,535,305 bytes, 43.3% less than the sum of their
individual frame sizes. Shuffling preserved every geometry cell but still
required 2.93 MB to preserve file order.

| Deflector export | Current CPU | Best CPU | CUDA | Vulkan | Reused cells | New frame bytes |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Original | 17.62 | 10.29 | 10.16 | 40.88 | 0/2 | 217,200 |
| Move one side | 18.60 | 10.06 | 9.78 | 39.23 | 0/1 | 216,028 |
| Move both sides | 17.47 | 10.52 | 9.97 | 40.98 | 0/3 | 217,812 |
| Reverse face order | 13.02 | 6.20 | 5.79 | 36.45 | 3/3 | 16,739 |
| Restore original | 9.91 | 4.95 | 4.63 | 28.78 | 2/2 | 0 |

On this small export CUDA saved less than 0.6 ms per revision versus the
optimized CPU. Vulkan was slower on all five. The original 3,625,595-byte
ASCII file took 17.70 ms through raw CPU chunking and compression and
occupied 483,097 framed bytes. It is a different input from the binary
export, so comparing those two times would mix format and hardware effects.

### Timing and storage

History mode starts with binary STL bytes in host memory. Each trial
parses the file, orders the triangles, encodes the cells and hashes all
chunks. It compresses only new chunks. The GPU times include allocation,
upload, synchronization and readback. The clock stops when all new frames
are ready in memory. Source conversion, disk I/O, reference checks, metadata
and publication are outside the clock.

The six methods see identical prior content. Each gets a warmup and six
timed rounds in rotating order. Each trial must produce the same ordered
chunk hashes and identical new frames. The decoder reconstructs the input
from prior and new chunks and checks every byte. Only then can the next
revision reuse these frames. Storage counts one tag byte plus each distinct
raw or zstd payload, including HEAD, GEOM, AUX and ORD. Each series starts
with its own empty store. Reverts still go through the full encoder.

### DrivAer inputs

The [AutoCFD5 sources](../../../corpus/manifest.json) include the actual
coarse baseline (2a) and front-wheel-deflector variant (2b) as OpenFOAM
volume meshes. [The exporter](drivaer.py) checks the archive lengths and
SHA-256 digests, then verifies `boundary`, `faces` and `points` against the
[member inventory](../../results/full.json). It exports every patch except
`domain_*`, triangulating polygons as fans in their original winding.
Normals use the double-precision points before conversion to binary32.

Each vehicle exceeds the per-file limits, so the exporter groups patches
into six binary STLs: body and grilles, notchback and underbody including
mirrors, front and rear wheel hardware, and front and rear tires.
The six pairs cover 11,003,494 triangles in 2a and 11,100,106 in 2b.
Vehicle totals sum the six independent medians. The best CPU column uses
the fastest CPU method for each part. These are surface measurements.
The [volume mesh study](../polymesh_gpu.py) tests OpenFOAM directly.

The separate workshop deflector STL is ASCII. Its CPU control runs raw
content-defined chunking, hashing and compression on the original text.
The GPU comparison uses a verified binary32 export of the 14,746 facets.
It keeps facet order and normals and omits the ASCII color and formatting.
The controlled edits move the negative-Y deflector up 0.001 along Z, then
the positive-Y one by the same amount, reverse the face order, and restore
the baseline. The byte-exact guarantee applies separately to the text
control and the binary inputs. Conversion between them loses information.

## Ranked vertices on a Colab T4

The [first ranked run](results/rank-t4.json) used two logical Xeon CPUs and
two Rayon workers. Each number is the median of six warm trials, in
milliseconds. Every GPU trial includes a fresh upload, memory allocation,
device work, synchronization, readback and the remaining CPU work.
These single-mesh runs start from parsed geometry and compress every chunk
occurrence. Compare methods within the same experiment.

| Input | Current CPU | Best CPU | CUDA | Vulkan | CUDA vs best CPU | Vulkan vs best CPU |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Counter | 67.13 | 39.73 | 31.58 | 38.62 | 1.26× | 1.03× |
| PyVista | 238.62 | 140.54 | 95.98 | 111.65 | 1.46× | 1.26× |
| Wing | 730.64 | 425.41 | 262.03 | 318.12 | 1.62× | 1.34× |
| Shuffled wing | 791.89 | 537.71 | 331.84 | 373.99 | 1.62× | 1.44× |

The [repeat on a fresh Colab session](results/rank-t4-repeat.json) used the
same executable, CUDA source, driver, inputs and thread counts. The fastest
CPU control was `cpu_scatter` on the counter and `cpu_rank` on the others.

| Input | Current CPU | Best CPU | CUDA | Vulkan | CUDA vs best CPU | Vulkan vs best CPU |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Counter | 104.22 | 62.27 | 46.06 | 61.44 | 1.35× | 1.01× |
| PyVista | 219.53 | 133.68 | 94.77 | 107.38 | 1.41× | 1.24× |
| Wing | 680.59 | 390.50 | 247.52 | 295.64 | 1.58× | 1.32× |
| Shuffled wing | 742.74 | 489.62 | 288.02 | 351.64 | 1.70× | 1.39× |

On the 983,040-triangle wing, the new CPU path alone saved 305 ms. CUDA
saved a further 163 ms, and Vulkan saved 107 ms. Both beat the best CPU
control in every paired round on both large inputs in both sessions. These
absolute savings refer to the first run. The 83,750-triangle
counter has a much smaller margin for Vulkan. Use the same-run CPU controls
when comparing methods: Colab scheduling and GPU clocks vary.

For large meshes on a long-lived T4 worker, prioritize the ranked CUDA implementation.
The ranked CPU path also improved on the existing CPU implementation
for all inputs. Test Vulkan on additional hardware before choosing a
portable default. These runs cover one GPU model and two logical CPUs.
They exclude cold initialization, validation and repository I/O. They
do not measure `talos add`, checkout or the existing UGRID and OpenFOAM
CUDA plugins.

### Where the time went

The wing has 491,524 distinct vertices. The two GPU paths each upload
35.39 MB and return 17.69 MB of ranks, original vertex bits and file
indices. The earlier compact path returned only 3.93 MB but required
the CPU to rebuild the triangle keys. With complete ranks, a cell can
assign its own vertex indices with a bitmap. This removes a sort of all
its corners and three binary searches per triangle. Each cell still writes
its original local dictionary, so an edit cannot renumber stored cells
elsewhere in the file.

The CUDA version sorts all corner keys with CUB, detects runs of equal
vertices and computes the rank of each corner. The Vulkan version first
groups equal vertex words in a hash table, checks every collision and
radix-sorts the distinct keys. Both sort rotated face triples with a
stable radix sort. These are two implementations of the same ordering
contract, with different kernels. The measurement does not isolate the
cost of the graphics API.

The CPU runs normal predictor selection during GPU ranking. `Rank` includes
the wait for both tasks; pure CPU methods count predictor selection in
`Encode`. CUDA event intervals and Vulkan timestamps cover different
parts of staging and queueing. Use wall-clock totals for comparisons.
`state_memory_sm_pcie` counts half-second samples of power state, memory
and SM clocks in MHz, and PCIe generation during the run. Setup and checks
are reported separately. The result applies to a warm process.

There are four CPU controls: the current Talos sorter and cell encoder
(`cpu`), a smaller prefix/index sort (`cpu_index`), the Talos sorter with
local index assignment during deduplication (`cpu_scatter`), and a CPU hash
table plus the same bitmap encoder as the GPUs (`cpu_rank`). The last was
the fastest CPU path on all four inputs in the first run. All methods use
the same serial zstd policy. They rotate through every trial position once.

Each ranked trial checks the expanded faces, stable file order, frozen
segmentation, predictor, bounding boxes, geometry hash and ordered chunk
bytes against Talos. The production decoder reads only the trial's restored
chunks. All 336 trials across two runs, including warmups, recovered the
original bytes with the same compressed frame sizes.
The packed face key supports at most 2,097,152 unique vertices. The harness
stops on larger dictionaries, failed device operations or a mismatch.

## Overlapping work across four meshes

The [stream trial](results/stream-t4.json) used the earlier compact Vulkan
method with flap angles of 10°, 12°, 14° and 16°. All four inputs were
uploaded afresh. A producer could prepare one more mesh while the CPU
encoded the current one. The timer includes filling and draining the
pipeline. Validation ran after each batch, holding all four outputs in
memory. Four warm rounds gave these median times:

| Method | Four meshes | Time per mesh | Wait for GPU results per batch |
| --- | ---: | ---: | ---: |
| Current CPU | 3,111 ms | 778 ms | — |
| CPU index | 3,766 ms | 942 ms | — |
| Serial compact | 2,783 ms | 696 ms | 393 ms |
| Overlapped compact | 2,487 ms | 622 ms | 99 ms |

Overlap reduced batch time by 10.6% versus the serial compact method.
The ranked study times individual meshes. Combining ranking with this
pipeline would need its own measurement.

## Initial experiment: reducing readback

[Raw trials](results/t4.json) from one Tesla T4 with driver 580.82.07, two
logical Xeon CPUs and two Rayon workers. Times are warm median milliseconds
through CPU compression. All 120 trials, including warmups, restored the
original STL bytes. GPU initialization took 431 ms, with a further 10–38 ms
of buffer setup per input. Both costs are outside this table.

| Input | Triangles | CPU | CPU index | Full | Compact | Resident |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Counter | 83,750 | 72.47 | 71.37 | 71.18 | 64.78 | 65.82 |
| PyVista | 300,000 | 255.47 | 226.08 | 243.08 | 246.33 | 239.06 |
| Wing | 983,040 | 704.63 | 686.08 | 706.68 | 739.79 | 679.42 |
| Shuffled wing | 983,040 | 780.98 | 793.47 | 914.72 | 841.80 | 802.97 |

On the wing, compact output cut readback from 39.32 MB to 3.93 MB
(13.41 to 1.36 ms). Counting the 35.39 MB upload, total payload fell 47.4%.
Copying the result into CPU memory took 0.77 ms instead of 7.69 ms. Rebuilding
and refining the triangles cost 95.54 ms with compact output and 78.89 ms
with full keys. CPU encoding after grouping took 480.80 ms in the compact
case, followed by 44.99 ms of zstd. The compact GPU path spent more time
in radix grouping alone (66.77 ms) than in both device transfers.

The fastest method varied with the input. Shuffling the wing left geometry
unchanged but increased the compact radix time to 112.24 ms. Host times
also varied substantially: the compact wing totals ranged from 688 to
1,056 ms. Five repeats on one shared host are too few for a default change.

### What the initial comparison measures

Each method starts from the same parsed binary STL in host memory. The `Group`
time ends when the CPU has the exact sequence of `CanonicalTriangle` records
required by `mesh-cells-v1`.

| Method | Upload per triangle | Readback per triangle | Work |
| --- | ---: | ---: | --- |
| `cpu` | 0 | 0 | Talos `canonicalize_and_sort` with Rayon |
| `cpu_index` | 0 | 0 | CPU sort of smaller prefix/index records, followed by reconstruction and tie sorting |
| `full` | 36 B | 40 B | GPU grouping; return all three Morton keys and the packed index and rotation |
| `compact` | 36 B | 4 B | GPU grouping; return the packed index and rotation and regenerate keys on the CPU |
| `resident` | 0 | 4 B | Same as compact, reusing the previous upload of this exact mesh |

The resident case estimates the benefit of keeping unchanged vertices on the
device. A first encode must pay for the upload. Every GPU method generates
fresh keys and performs the same radix passes. Normals and attributes stay
on the host. The key is Talos's spatial Morton code. Content hashes, normal
prediction and all compression stay on the CPU. Curvature is outside this test.

`Total` includes grouping, geometry hashing, normal predictor selection, cell
segmentation, GEOM/AUX/ORD/HEAD encoding, stream chunking and serial level-3
zstd with the Talos size gate. It excludes parsing, setup, validation, semantic
metadata, disk I/O, deduplication and repository updates. Frame sizes count
every chunk occurrence. These timings cover the in-memory path through
compression; `talos add` does additional work.

The order rotates so each method occupies each position once over five
measured rounds. Round zero warms all methods. `Dispatch` includes staging,
submission, GPU work, synchronization and copying results into host memory.
`Upload`, `Keys`, `Radix` and `Readback` use on-device timestamp intervals.
Their boundaries can include synchronization. In particular, a resident
upload interval contains two timestamp writes with no payload copy. `Stage in`
and `Copy out` measure the CPU copies. `Rebuild & refine` is the rest of
grouping after dispatch. Medians are calculated separately.

For every run the harness checks stable prefix grouping before tie resolution,
then compares every vertex word, key, rotation and file index with the Rayon
reference. It decompresses frames, checks the contents against a fresh Talos
encode, and passes the restored chunks to `decode_layout` for an exact byte
comparison. An error stops the run. The device preflight includes signed zero,
infinities, NaN payloads, degenerate and repeated faces, partial workgroups
and large ties.

## Reproduce

From the repository root, use a recent stable Rust toolchain and a separate
target directory. The local tests run without a GPU. A device check requires
Vulkan compute with subgroups and timestamps. `--software-check` explicitly
selects a Vulkan CPU adapter such as Mesa llvmpipe for correctness testing.

```bash
study=research/benchmarks/gpu_grouping
export CARGO_TARGET_DIR="$PWD/target/gpu-grouping"
cargo test --release --locked --manifest-path "$study/Cargo.toml"
cargo run --release --locked --manifest-path "$study/Cargo.toml" -- --check
cargo run --release --locked --manifest-path "$study/Cargo.toml" -- --rank --software-check
```

For Colab, build on x86-64 Linux with a compatible glibc and an authenticated
`colab` CLI. The runner requests one T4 and releases it on exit. Authentication
defaults to ADC; set `COLAB_AUTH=oauth2` to use the CLI's interactive login.
Colab usage consumes compute units.

```bash
bash "$study/colab.sh" rank > /tmp/talos-rank.json
python "$study/summary.py" /tmp/talos-rank.json
python -m unittest discover -s "$study"
```

Use `history` for the vehicle, deflector and wing revisions. It downloads
about 7.1 GB on the VM and needs at least 21 GB of scratch disk. The results
include source and export digests. Keep workshop inputs and derivatives
private. Locally, `--history /absolute/path/to/rank.so DIR...` processes
each directory's binary STL files in filename order and adds the wing
series. Individual non-binary file arguments run as raw CPU controls.

The other modes are `single` for the initial experiment and `stream` for
the four-wing batch. The runner uploads the compressed executable.
Ranked and history modes also upload `rank.cu` and compile the verified
source with the VM's `nvcc` for the T4. Load only trusted libraries
when running `--rank` or `--history` locally. Both GPU backends are
required for hardware ranking comparisons.

It verifies the executable digest, downloads `counter.unitsmm.STL` and
`woman.stl` on the VM for the single-mesh studies, and checks their
sizes and SHA-256 values against
[the engineering corpus](../engineering/sources.json). The benchmark generates
the wing with Talos's own fixture generator. Results contain no model bytes.
The executable also accepts local binary STL paths; it adds the generated wing
and a deterministic shuffle. The largest mesh must fit in one 36-byte-per-face
storage binding and the readback buffer. Oversized meshes stop the experiment.
