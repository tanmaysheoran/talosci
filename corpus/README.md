# DrivAer coarse `points` delta benchmark

This is a reproducibility note for an experimental codec outside TalosCI production.
Use Bash, GNU tar, `cmp`, and a `.venv/bin/python` with NumPy, SciPy, and
PyArrow with Zstd support. The measured run used Python 3.13.5, NumPy 2.5.5,
SciPy 1.18.1, PyArrow 26.0.1, and an 8-thread Linux host with 7.7 GiB RAM.
Allow about 13 GiB for the external corpus and optional file round trip, and
about 1 GiB of free space in the benchmark scratch directory.

## Fetch and extract

Run from the repo root and keep the shell variables for the commands below.
The fetch uses the default external directory, `../talosci-corpus`. Extract
only the two `constant/polyMesh/points` members. The **2b archive's internal
directory starts with `Case_2a`**, so keep each archive in its own extraction
directory and check the exact paths.

```bash
set -e
env -u TALOS_CORPUS_DIR .venv/bin/python scripts/fetch-corpus.py --set autocfd5-drivaer-coarse

root=../talosci-corpus/autocfd5-drivaer
mkdir -p "$root/extracted/2a" "$root/extracted/2b"
tar -xzf "$root/Case_2a_DrivAer_Notchback_baseline_COARSE_OF.tar.gz" \
  -C "$root/extracted/2a" --no-recursion --anchored --wildcards --no-wildcards-match-slash \
  './Case_*_DrivAer_Notchback_baseline_COARSE_OF/constant/polyMesh/points'
tar -xzf "$root/Case_2b_DrivAer_Notchback_deflectors_COARSE_OF.tar.gz" \
  -C "$root/extracted/2b" --no-recursion --anchored --wildcards --no-wildcards-match-slash \
  './Case_*_DrivAer_Notchback_deflectors_COARSE/constant/polyMesh/points'

base="$root/extracted/2a/Case_2a_DrivAer_Notchback_baseline_COARSE_OF/constant/polyMesh/points"
target="$root/extracted/2b/Case_2a_DrivAer_Notchback_deflectors_COARSE/constant/polyMesh/points"
test -f "$base"
test -f "$target"
```

## Benchmark and verify

```bash
mkdir -p /tmp/opencode
.venv/bin/python -u scripts/benchmark_polymesh_delta.py benchmark \
  "$base" "$target" --block-points 262144 --workers 8 --temp-dir /tmp/opencode
```

To verify against a reconstructed file rather than a hash sink:

```bash
(
  work=$(mktemp -d "$root/points-roundtrip.XXXXXX")
  trap 'rm -f -- "$work/points.patch" "$work/reconstructed.points"; rmdir -- "$work"' EXIT
  .venv/bin/python scripts/benchmark_polymesh_delta.py encode \
    "$base" "$target" "$work/points.patch" --block-points 262144 --workers 8
  .venv/bin/python scripts/benchmark_polymesh_delta.py decode \
    "$base" "$work/points.patch" "$work/reconstructed.points"
  cmp "$target" "$work/reconstructed.points"
)
```

## Measured result

The current Talos raw-file storage control is reproducible with
`TMPDIR=/tmp/opencode cargo run --offline --release -p talos-core --example raw_cdc_delta -- "$base" "$target"`.
FastCDC and `FsChunkStore` measured **1,523,022,072 bytes** for 2a standalone and
**1,556,024,036 bytes** for 2b standalone. Given 2a, the incremental cost of
2b was **1,555,935,484 bytes**, reusing **1** of 2b's **1,376** unique chunks.
The prototype patch saves **606,028,396 bytes (38.95%)** versus that
incremental cost. These are stored frame lengths for unique chunks in the
two raw `points` files, including chunk framing but excluding manifests,
repository metadata, and filesystem allocation overhead.

| Input | Points | File bytes | SHA-256 |
| --- | ---: | ---: | --- |
| 2a base | 72,097,379 | 1,730,338,592 | `a499cc4f70d79795684a888671551772d93b1507a1c0b80468fcbf606169f05b` |
| 2b target | 73,330,446 | 1,759,932,218 | `5bd355989f7675b4b24a974ba7ce19663b74fa81da52de9e847130d76fd0b919` |

| Encoding | Total bytes | Encode time | Nearest-patch savings |
| --- | ---: | ---: | ---: |
| Raw target | 1,759,932,218 | — | 810,025,130 (46.03%) |
| Plain Zstd | 1,553,653,212 | 11.68 s | 603,746,124 (38.86%) |
| Byte-shuffled Zstd | 1,172,824,923 | 11.24 s | 222,917,835 (19.01%) |
| Same-index XOR, shuffle, Zstd | 1,326,265,498 | 10.95 s | 376,358,410 (28.38%) |
| Nearest-point patch | **949,907,088** | **102.15 s** | — |

The patch contains 17,039,837 bytes of compressed labels, 932,864,523 of
compressed XOR residuals, 340 of compressed header/trailer, and 2,388 of
framing and digests. Input identity scanning took **8.65 s**, reported
separately. Encoding includes the **48.62 s** tree build. Decode took
**17.72 s**, including base verification, and matched the target length and
SHA-256 above by streaming to a hash sink with no output-file write.
The controls measure the full serialization without retaining it. Total wall
time was **162.87 s**; peak process RSS was **4,574.1 MiB**.

The encoder queries a single mmap-backed `cKDTree` for the nearest base point
to each finite target point, allowing several targets to use the same base
label. It keeps target order and stores explicit little-endian `uint32`
labels as block-local modular differences. It XORs raw float64 coordinate
bits with the selected base's bits and shuffles labels by byte lane and
residuals by axis and byte lane. All controls and the patch use Zstd level 3
and blocks of 262,144 target points with length-prefixed frames. The patch
preserves signed zeros, duplicates, and every header/trailer byte. Base and
target size/SHA-256 and the patch checksum are included in the size. Decoding
needs the exact parent file and patch, with no spatial search. Savings exclude
the parent transfer and apply to this ordered pair of `points` files only,
not mesh connectivity or the complete OpenFOAM cases.

## Point differences by distance to the deflectors

```bash
OPENBLAS_NUM_THREADS=1 OMP_NUM_THREADS=1 \
  .venv/bin/python -u scripts/compare-polymesh-points.py "$base" "$target" \
  --geometry --full-tree --sample 200000 --seed 0 \
  --focus "$root/DrivAer_front_wheel_deflectors_geometry.stl.gz"
```

Each direction samples 200,000 vertices uniformly without replacement and
searches every vertex of the opposite mesh. `--full-tree` uses more memory to
reuse one whole reference tree per direction; omit it for blockwise indexing.

| Direction | Distance to focus | Queries | p90 nearest distance (m) | Within 10% of local spacing |
| --- | --- | ---: | ---: | ---: |
| 2a → 2b | Overall | 200,000 | 5.92 × 10⁻⁶ | 98.97% |
| 2b → 2a | Overall | 200,000 | 7.00 × 10⁻⁶ | 97.31% |
| 2a → 2b | 0–5 cm | 651 | 0.01845 | 35.33% |
| 2b → 2a | 0–5 cm | 2,502 | 0.00558 | 9.07% |
| 2a → 2b | 2–5 m | 98,716 | 6.07 × 10⁻⁶ | 99.23% |
| 2b → 2a | 2–5 m | 97,259 | 6.09 × 10⁻⁶ | 99.28% |

Focus distances are to the nearest STL vertex. Local spacing is the distance
from the chosen reference vertex to its closest noncoincident neighbor. It is a
proxy for mesh resolution, not cell size or point correspondence. All sampled
vertices had valid spacing; the statistics include exact zero distances.

## Connectivity under reciprocal vertex pairing

Run from the repo root with the relative point-file paths `$base` and `$target`
and the corpus path `$root` defined above. Allow about **11 GiB** of additional
extracted data and **at least 10 GiB** of transient partition space. Set
`TMPDIR` to a disk-backed directory, such as the corpus directory below.

```bash
tar -xzf "$root/Case_2a_DrivAer_Notchback_baseline_COARSE_OF.tar.gz" \
  -C "$root/extracted/2a" --skip-old-files --no-recursion --anchored --occurrence=1 \
  './Case_2a_DrivAer_Notchback_baseline_COARSE_OF/constant/polyMesh/'{boundary,faces,owner,neighbour}
tar -xzf "$root/Case_2b_DrivAer_Notchback_deflectors_COARSE_OF.tar.gz" \
  -C "$root/extracted/2b" --skip-old-files --no-recursion --anchored --occurrence=1 \
  './Case_2a_DrivAer_Notchback_deflectors_COARSE/constant/polyMesh/'{boundary,faces,owner,neighbour}

# Choose a new filename; the generator refuses to overwrite an existing map.
map="$root/drivaer-2b-to-2a-mutual.u32"
.venv/bin/python scripts/pair-polymesh-points.py "$base" "$target" "$map" --workers 8
printf '%s  %s\n' \
  'b47c912586bb0accce21e01e82a87f5a4d765a2adeaa36eadd9a8d7bfb049ed8' "$map" |
  sha256sum -c -

TMPDIR="$(realpath "$root")" cargo run --offline -j 1 --release -p talos-core \
  --example polymesh_connectivity -- "${base%/points}" "${target%/points}" "$map"
```

The reciprocal-nearest target-to-base map uses no distance cutoff. It took
**227.95 s** to generate and contains 293,321,784 bytes. The connectivity run
with the separation counts took **327.71 s** in the program. A retained face
has a unique matching polygon cycle after vertex remapping, allowing rotation
and reversal. A retained cell has a unique baseline cell with exactly the same
mapped incident faces.

| Entity | Paired or retained | 2b total | Share of 2b total |
| --- | ---: | ---: | ---: |
| Vertices | 72,016,983 | 73,330,446 | 98.21% |
| Faces | 203,487,274 | 207,956,264 | 97.85% |
| Internal faces | 197,283,660 | 201,681,917 | 97.82% |
| Boundary faces | 6,203,614 | 6,274,347 | 98.87% |
| New deflector faces | 134 | 35,698 | 0.38% |
| Cells | 65,803,883 | 67,320,827 | 97.75% |

Of the target faces, 4,354,304 lacked a vertex pair and 114,686 had all
vertices paired but no matching cycle. Of the 6,203,614 retained target
boundary faces, 6,203,072 kept the patch name, 384 mapped to another patch,
and 158 mapped to baseline internal faces. The 134 polygon matches on the
new `Body_wheel_deflector` patch do not establish a previous deflector patch;
2a has no patch by that name.

The counts below are cumulative. Each retained face or cell is classified by
its largest Euclidean separation across all paired vertices. The zero column
means numeric coordinate equality, not bit-exact equality. The thresholds
are applied after matching and do not change the unrestricted matches.

| Entity | 0 m | ≤ 1e-6 m | ≤ 1e-5 m | ≤ 1e-4 m | ≤ 1e-3 m | Unrestricted |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Paired vertices | 3,242,443 | 38,946,464 | 67,951,297 | 71,434,621 | 71,965,537 | 72,016,983 |
| Retained faces | 8,497,382 | 105,344,050 | 190,136,544 | 201,876,799 | 203,400,737 | 203,487,274 |
| Retained internal faces | 8,464,921 | 102,728,404 | 184,408,389 | 195,712,706 | 197,198,811 | 197,283,660 |
| Retained boundary faces | 32,461 | 2,615,646 | 5,728,155 | 6,164,093 | 6,201,926 | 6,203,614 |
| Retained new deflector faces | 0 | 0 | 0 | 0 | 51 | 134 |
| Retained cells | 2,727,035 | 33,268,671 | 61,032,371 | 65,218,233 | 65,773,349 | 65,803,883 |

## Full `polyMesh` directory delta

This Linux prototype operates on flat directories of regular files. It
supports little-endian OpenFOAM binary `float64` points, `faceCompactList`
faces with 32-bit offsets and labels, and 32-bit owner/neighbour labels
(including padded `-1` neighbours). Pairing uses no distance cutoff; the
patch reproduces exact file names and bytes, not filesystem metadata.
Decoding requires the exact parent directory and patch. This experiment does
not change the production VCS storage path.

Run from the repo root after fetching the archives; no earlier extraction or
experiment is required. Budget about **14 GiB** for the two extracted
directories, at least **10 GiB** of transient encoding scratch, **1.30 GiB**
for the patch, and **7.08 GiB** for the restored target. About **26 GiB free
after fetching** covers the workflow as shown. Put the workspace on disk,
not on a RAM-backed `/tmp`.

```bash
set -euo pipefail
root="$(realpath ../talosci-corpus/autocfd5-drivaer)"
case_a=Case_2a_DrivAer_Notchback_baseline_COARSE_OF
case_b=Case_2a_DrivAer_Notchback_deflectors_COARSE  # 2b archive's internal name
base_mesh="$root/extracted/2a/$case_a/constant/polyMesh"
target_mesh="$root/extracted/2b/$case_b/constant/polyMesh"
members=(boundary cellZones faceZones faces neighbour owner points)
mkdir -p "$root/extracted/2a" "$root/extracted/2b"
tar -xzf "$root/$case_a.tar.gz" \
  -C "$root/extracted/2a" --skip-old-files --no-recursion --anchored --occurrence=1 \
  "./$case_a/constant/polyMesh/"{boundary,cellZones,faceZones,faces,neighbour,owner,points}
tar -xzf "$root/Case_2b_DrivAer_Notchback_deflectors_COARSE_OF.tar.gz" \
  -C "$root/extracted/2b" --skip-old-files --no-recursion --anchored --occurrence=1 \
  "./$case_b/constant/polyMesh/"{boundary,cellZones,faceZones,faces,neighbour,owner,points}

cargo build --offline --release -p talos-core \
  --example polymesh_delta --example raw_cdc_delta
work="$(mktemp -d "$root/full-polymesh-delta.XXXXXX")"
mkdir "$work/cas-scratch" "$work/encode-scratch" "$work/decode-scratch"
TMPDIR="$work/cas-scratch" target/release/examples/raw_cdc_delta \
  "$base_mesh" "$target_mesh"

.venv/bin/python scripts/polymesh_delta.py encode \
  "$base_mesh" "$target_mesh" "$work/patch" --workers 8 \
  --scratch-dir "$work/encode-scratch"
.venv/bin/python scripts/polymesh_delta.py decode \
  "$base_mesh" "$work/patch" "$work/restored" \
  --scratch-dir "$work/decode-scratch"

inventory() {
  find "$1" -mindepth 1 -maxdepth 1 -printf '%f\n' | LC_ALL=C sort
}
diff -u <(inventory "$target_mesh") <(inventory "$work/restored")
for name in "${members[@]}"; do
  cmp -- "$target_mesh/$name" "$work/restored/$name"
done
```

### Measured 2a → 2b result

| 2b representation | Bytes |
| --- | ---: |
| Raw `polyMesh` directory | 7,598,894,369 |
| Current Talos raw-CDC incremental framed storage, given 2a | 4,275,757,831 |
| Complete directory delta, given 2a | **1,397,581,431** |

The raw-CDC control used FastCDC and `FsChunkStore`: it reused 2 of 5,922
target chunks and counts stored chunk frames, excluding layouts, database
metadata, and filesystem allocation. The complete delta includes
`points.delta` (949,907,088 bytes), `topology.delta` including all topology
maps (447,662,861 bytes), literal `boundary`, `cellZones`, and `faceZones`
(9,313 bytes total), and the manifest (2,169 bytes). It saved
**2,878,176,400 bytes (67.31%)** versus the current incremental storage
control for this mesh pair.

| Stage | Wall time | Peak process RSS |
| --- | ---: | ---: |
| Raw-CDC control (including Cargo) | 237.76 s | 3,991.5 MiB |
| Encode (including pairing) | 751.96 s | 6,620.4 MiB |
| Decode (including verification) | 270.61 s | 6,500.9 MiB |

The restored directory passed the inventory check and `cmp` on all seven
files. Its lengths and SHA-256 hashes also matched an independent streaming
inventory of the original 2b archive.
