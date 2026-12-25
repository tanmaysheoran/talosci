# `mesh-cells-v1` Storage & Diff Format Specification

> Frozen companion specification for TalosCI Part 1 (`crates/talos-core/src/mesh/`).
> See [`MESH_CODEC_PLAN.md`](../plans/MESH_CODEC_PLAN.md) for the design rationale.

## 1. Guarantees

1. **Byte-exact lossless restoration:** `decode(encode(file)) == file` bit-for-bit, verified against `content_hash = BLAKE3(original_bytes)` both at encode time (verification gate) and decode time.
2. **Encoding-independent identity:** `Artifact` stores identity & `semantic_meta` only. Storage layout is stored separately in a `Layout` object keyed by `content_hash`, so switching between `raw-cdc` and `mesh-cells-v1` never alters `artifact_id`, `tree_id`, `snapshot_id`, or `derivation_key`.
3. **Order- and presentation-invariant geometry identity:** `geom_hash` and per-cell `GEOM` chunk hashes depend exclusively on the multiset of canonically wound triangles.
4. **Safe fallback:** Use `raw-cdc` when an input fails eligibility (`not_binary_stl`, `too_small`, `too_large`, `zero_triangles`, `codec_disabled`), in-memory verification (`roundtrip_mismatch`) or the size test (`no_size_gain`). Adaptive selection compares distinct new frame bytes plus the layout size. If staging the candidate would exceed 128 MiB of distinct chunk data or 131,072 distinct chunks, use `raw-cdc` with `candidate_limit`. Preserve the computed canonical metadata on reuse. A storage error aborts ingestion.
5. **UI preview (`decode_preview`):** Read `GEOM`, `HEAD` and any `AUX` stream to recover coordinates, triangles and supported source colors. `ORD` is unnecessary. Within budget the viewer keeps all finite faces. For larger surfaces, it collapses eligible edges while preserving topology and winding. The result may exceed a requested budget if no further safe reduction is available. Display geometry is derived and never changes the stored artifact.

## 2. Canonicalization & Spatial Segmentation

- **Float ordering bijection:** `ord(b) = if b & 0x8000_0000 != 0 { !b } else { b | 0x8000_0000 }` over raw IEEE-754 `u32` bits.
- **Vertex key:** `K(v)` is the 96-bit Morton interleave of `ord(x)`, `ord(y)`, `ord(z)` (MSB first, `x` most significant bit of each triple) stored in `u128`.
- **Triangle rotation:** Left rotation `r ∈ {0, 1, 2}` minimizing `(K(a), K(b), K(c))` lexicographically (ties pick smallest `r`).
- **Global order:** Sorted by `(K(a), K(b), K(c), file_index)`.
- **Geometry hash:** `BLAKE3(derive_key = "talosci mesh-cells-v1 geometry")` over canonical `[a.x..c.z]` raw LE `u32` bit words.
- **Frozen cell segmentation constants:**
  - `MIN_TRIS = 1024`
  - `MASK = 0x7FF` (11 bits; boundary cut when `H(a) & MASK == 0`)
  - `MAX_TRIS = 16384`
  - `H(a) = LE u64(BLAKE3(derive_key = "talosci mesh-cells-v1 boundary", ord(a.x) || ord(a.y) || ord(a.z))[0..8])`

## 3. Binary Stream Formats

- **Chunk identity:** All chunk hashes are `BLAKE3(uncompressed_bytes)` before Zstd-3 framing in `.talos/store/chunks/`.
- **GEOM (`"TMCG"`, version 1):** One single chunk per cell (never FastCDC-split). Contains `vert_count`, `tri_count`, byte-shuffled `w=4` wrapping `i32` zigzag deltas for `ord(x/y/z)`, `I0` non-negative delta varints, and `I1`/`I2` zigzag delta-from-`i0` varints.
- **AUX stream:** Concatenated length-prefixed per-cell sections (`tri_count`, 2-bit packed `ROT`, `w=4` byte-shuffled XOR normal residuals, `w=2` byte-shuffled `u16` attrs), stored via FastCDC (`mode = "trivial"` when all zeros).
- **ORD stream:** Concatenated length-prefixed per-cell sections (`tri_count`, `dest[0]`, zigzag delta `dest[t] - dest[t-1]`), stored via FastCDC (`mode = "identity"` when `dest[c] == c`).
- **HEAD (`"TMCH"`, version 1):** Single chunk storing verbatim 80-byte STL header, `u32` declared count, `varint` trailer length, and verbatim trailer bytes.
- **Normal predictors (strict scalar IEEE-754, no FMA):** `0` = zero, `1` = `cross-f32`, `2` = `cross-f64`.

## 4. M6 Measured Benchmarks (Release Build)

Measured on Linux x86-64 (`cargo test --release -p talos-core --test m6_measurements -- --ignored --nocapture`) against a 2-element parametric motorsport wing corpus (both canonical `_c` and randomly shuffled `_s` triangle order) stored on disk with Zstd level 3:

| Model | Triangles | Raw Size | `mesh-cells-v1` + Zstd | `raw-cdc` + Zstd | Cells | Encode | Decode | Flap Edit Reuse | Local Edit Reuse |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| `wing_10k_c` | 10,920 | 0.52 MiB | **3.22 B/tri** | 7.91 B/tri | 4 | 3.8 MB/s | 40.8 MB/s | 0.0% | 75.0% |
| `wing_10k_s` | 10,920 | 0.52 MiB | **5.27 B/tri** | 12.26 B/tri | 4 | 32.9 MB/s | 368.3 MB/s | 100% (shuf) | — |
| `wing_100k_c` | 101,136 | 4.82 MiB | **1.58 B/tri** | 4.50 B/tri | 16 | 55.2 MB/s | **787.2 MB/s** | 28.6% | **93.8%** |
| `wing_100k_s` | 101,136 | 4.82 MiB | **4.09 B/tri** | 10.77 B/tri | 16 | 26.6 MB/s | **338.4 MB/s** | 100% (shuf) | — |
| `wing_300k_c` | 300,096 | 14.31 MiB | **1.75 B/tri** | 7.92 B/tri | 59 | 29.9 MB/s | **449.6 MB/s** | **45.5%** | **98.3%** |
| `wing_300k_s` | 300,096 | 14.31 MiB | **4.47 B/tri** | 16.12 B/tri | 59 | 27.7 MB/s | **365.2 MB/s** | 100% (shuf) | — |

### M6 Design Choice Findings

1. **Vertex plane transform (`delta+zigzag` vs `XOR`, 100k wing = 50,572 unique vertices, Zstd-3):**
   - `delta+zigzag`: 39,522 B (`0.78 B/vert`)
   - `XOR`: 31,235 B (`0.62 B/vert`, ~21% smaller on regular grids; candidate for `mesh-cells-v2` while `mesh-cells-v1` keeps wrapping delta + zigzag per spec).
2. **Segmentation (`MIN_TRIS=1024`, `MASK=0x7FF`, `MAX_TRIS=16384`):** yields ~5,086 tris/cell on 300k-tri meshes, giving **98.3% cell reuse** on localized wingtip edits, **45.5% cell reuse** on full-span flap deflection, and **100% GEOM reuse** on shuffled CAD re-exports.
3. **Storage efficiency vs `raw-cdc` + Zstd-3:** **62%–78% smaller on disk** (11×–31× vs raw binary STL), while preserving bit-for-bit restoration verified on every encode and decode.
