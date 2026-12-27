# STL grouping on a GPU with zstd on the CPU

This standalone Rust benchmark asks how much time a smaller GPU readback saves
when the CPU still needs the geometry for lossless encoding. It uses wgpu,
WGSL and Vulkan. The experiment leaves Talos installations and stored files
unchanged.

## Single-mesh results on Colab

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

## What the comparison measures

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
```

For Colab, build on x86-64 Linux with a compatible glibc and an authenticated
`colab` CLI. The runner requests one T4 and releases it on exit. Authentication
defaults to ADC; set `COLAB_AUTH=oauth2` to use the CLI's interactive login.
Colab usage consumes compute units.

```bash
bash "$study/colab.sh" > /tmp/talos-grouping.json
python "$study/summary.py" /tmp/talos-grouping.json
python -m unittest discover -s "$study"
```

The runner uploads the compressed executable and the public corpus manifest.
It verifies the executable digest, downloads `counter.unitsmm.STL` and
`woman.stl` on the VM, and checks their sizes and SHA-256 values against
[the engineering corpus](../engineering/sources.json). The benchmark generates
the wing with Talos's own fixture generator. Results contain no model bytes.
The executable also accepts local binary STL paths; it adds the generated wing
and a deterministic shuffle. The largest mesh must fit in one 36-byte-per-face
storage binding and the readback buffer. Oversized meshes stop the experiment.
