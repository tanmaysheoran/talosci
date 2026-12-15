# Talos Mesh Codec (`mesh-cells-v1`) — Design & Implementation Plan

> Companion to [`PLAN.md`](./PLAN.md) (Part 1, §1.2 storage engine and §1.5 typed diff).
> Scope: **only the mesh codec** — a lossless, byte-exact, spatially chunked storage encoding for triangle meshes that makes deduplication and geometric diff cheap.
> Status: design locked on 2026-12-14, to be built **inside Phase 1** (not deferred).

**Decisions already made by the builder**

| # | Decision | Choice |
|---|---|---|
| 1 | Restore fidelity | **Byte-exact.** `talos checkout` reproduces the original file bit for bit; `content_hash` stays the hash of the original bytes. |
| 2 | Timing | **Build now**, as part of Phase 1, alongside the CAS and `geom/` diff. |

All size and speed numbers in this document are **estimates to be measured in Milestone M6**, not results.

---

## 1. Problem and goals

### 1.1 Why byte-level chunking is weak for meshes

- Binary STL is an unordered triangle soup: 50 bytes per triangle, each vertex repeated in roughly six triangles.
- Exporters are free to emit triangles in any order. A re-export with a small geometry edit can reorder the whole file, so FastCDC finds almost no reusable byte ranges even when most of the geometry is unchanged.
- Zstd compresses raw `f32` data poorly.
- A byte-chunk hash says nothing about *where* in space a change happened, so `talos diff` must always process both full meshes.

### 1.2 Goals

1. **Byte-exact restore** of the original file, verified at `talos add` time.
2. **Order-invariant dedup:** the stored geometry of a mesh must not depend on triangle order, vertex rotation inside a triangle, normals, or the file header.
3. **Local edits stay local:** changing a few triangles changes a bounded number of stored chunks.
4. **Cheap diff:** identical chunk hash means identical triangle set; diff work scales with the size of the change, not the size of the mesh.
5. **Deterministic on every platform:** the same input bytes give the same chunks and hashes on Linux/macOS/Windows, x86-64 and ARM64.
6. **Safe fallback:** anything the codec cannot round-trip exactly is stored as plain `raw-cdc`. The codec can never lose data.

### 1.3 Non-goals for v1

- Lossy compression or quantization of stored artifacts (allowed later only for derived UI previews).
- ASCII STL, OBJ, STEP, VTK, OpenFOAM `polyMesh`, CFD field data. These stay `raw-cdc` in v1 (see §14 for the follow-up list).
- Out-of-core encoding of meshes that do not fit in RAM.
- Any change to the meaning of `content_hash`.

---

## 2. Design summary

```
original.stl ──parse──► triangles (bit patterns, never rounded)
                           │
                           ├─ canonicalize: rotate each triangle, sort all triangles by a Morton key
                           │
                           ├─ segment the sorted sequence into "cells" with a content-defined rule
                           │
                           ├─ per cell ──► GEOM blob   (welded vertices + indices)      → 1 chunk per cell
                           ├─ per cell ──► AUX section (rotation, normal residual, attr) ┐
                           ├─ per cell ──► ORD section (original file position)          ├─ concatenated streams,
                           └─ file     ──► HEAD blob   (80-byte header, count, trailer)  ┘  stored via normal FastCDC
```

Key ideas:

- **Floats are treated as 32-bit patterns everywhere.** No value is ever rounded, re-parsed or re-formatted. `-0.0`, NaN payloads and infinities survive.
- **Geometry is separated from "presentation".** Triangle order, rotation, normals, attribute bytes and header go into separate streams, so a pure re-export leaves every geometry chunk untouched.
- **The codec only transforms; the CAS compresses.** Codec output is delta-coded and byte-shuffled but not entropy-coded. The existing chunk store applies Zstd and hashes the pre-Zstd bytes, so Zstd level or library version never affects chunk identity.
- **Cells are Morton-ordered runs, cut by a content-defined rule.** This is content-defined chunking applied to the spatially sorted triangle sequence instead of to file bytes.

---

## 3. Required change to the object model (`PLAN.md` §1.3)

`PLAN.md` currently embeds `chunks` inside the `Artifact` object. With two encodings, that would make the artifact ID depend on how a file is stored. The same STL stored as `raw-cdc` on one machine and `mesh-cells-v1` on another would get different artifact IDs, which would break `derivation_key` cache hits and make re-encoding rewrite history.

**Change:** split storage layout out of the artifact.

- `Artifact` keeps identity only: `kind`, `media_type`, `size_bytes`, `content_hash`, `semantic_meta`. No `chunks`.
- A new object type `Layout` describes how the bytes with a given `content_hash` are stored.
- Lookup is by `content_hash`:
  - SQLite: `layouts(content_hash PRIMARY KEY, encoding, layout_id, created_at)`.
  - The `Layout` JSON carries its own `content_hash`, so the table can be rebuilt by scanning `store/objects/`.
  - Remotes store a pointer key `layouts/<content_hash>` → `layout_id`.
- One active layout per `content_hash`. Re-encoding (for example `raw-cdc` → `mesh-cells-v1`, or a future v2) swaps the layout and never touches artifacts, trees or snapshots.
- GC marks: snapshot → tree → artifact → `content_hash` → active layout → chunks.

### 3.1 `Layout` for `raw-cdc`

```json
{
  "type": "layout",
  "schema_version": 1,
  "content_hash": "<blake3 of original bytes>",
  "size_bytes": 14820412,
  "encoding": "raw-cdc",
  "chunks": [
    { "hash": "<chunk_blake3>", "offset": 0, "size": 1048576 }
  ]
}
```

### 3.2 `Layout` for `mesh-cells-v1`

```json
{
  "type": "layout",
  "schema_version": 1,
  "content_hash": "<blake3 of original bytes>",
  "size_bytes": 14820484,
  "encoding": "mesh-cells-v1",
  "frontend": "stl-binary",
  "geom_hash": "<blake3 of canonical triangle stream, see §5.5>",
  "triangle_count": 296408,
  "head": { "hash": "<chunk_blake3>", "size": 84 },
  "normals": { "predictor": 1 },
  "cells": [
    {
      "geom": "<chunk_blake3>",
      "geom_size": 131072,
      "tri_count": 4411,
      "vert_count": 2302,
      "bbox_min": [-450.0, -750.0, 220.0],
      "bbox_max": [-212.5, -701.25, 310.0]
    }
  ],
  "aux": { "mode": "stream", "size": 412000, "chunks": [ { "hash": "<chunk_blake3>", "offset": 0, "size": 412000 } ] },
  "ord": { "mode": "stream", "size": 610000, "chunks": [ { "hash": "<chunk_blake3>", "offset": 0, "size": 610000 } ] }
}
```

- `aux.mode` is `"trivial"` (no stream) when every rotation is 0, every normal residual is 0 and every attribute is 0.
- `ord.mode` is `"identity"` (no stream) when the file is already in canonical order.
- `bbox_*` cover finite coordinates only and use the same canonical float formatting as the rest of the object model. They are hints for diff and UI; decoding never depends on them.

---

## 4. Supported input (v1 frontend: binary STL)

### 4.1 Format recap

| Bytes | Content |
|---|---|
| 80 | free-form header |
| 4 | `u32` LE declared triangle count `n` |
| 50 × n | per triangle: normal `3×f32`, `v0 v1 v2` each `3×f32`, `u16` attribute byte count |
| rest | trailing bytes (not in the spec, but seen in the wild) |

### 4.2 Acceptance rules

The codec is attempted only if **all** hold; otherwise the file is stored as `raw-cdc` with a recorded reason:

1. Extension is `.stl` (case-insensitive) or detected kind is `cad.stl`.
2. File size ≥ 84 bytes and `size ≥ 84 + 50·n`.
3. File size > 64 KiB (smaller files stay single-chunk as in `PLAN.md` §1.2).
4. File size ≤ `codec.mesh.max_bytes` (default 2 GiB; v1 encodes in memory).
5. `n ≥ 1`.

A header that starts with `solid` does **not** by itself mean ASCII; the size equation in rule 2 decides. Files failing rule 2 are treated as ASCII or corrupt and go to `raw-cdc`.

Bytes after `84 + 50·n` are kept verbatim in the HEAD blob.

### 4.3 Fallback reasons (stored in the index, shown by `talos mesh inspect`)

`not_binary_stl`, `too_small`, `too_large`, `zero_triangles`, `roundtrip_mismatch`, `no_size_gain`, `codec_disabled`, `encoder_error`.

---

## 5. Canonical form

### 5.1 Ordered key for one float

```
ord(f): b = f.to_bits()
        if b & 0x8000_0000 != 0 { !b } else { b | 0x8000_0000 }
```

This is a bijection `u32 → u32` that sorts as: negative NaN < −∞ < … < −0.0 < +0.0 < … < +∞ < positive NaN. Because it is a bijection, two floats have equal keys only if they are bit-identical. No special cases are needed for NaN, infinity or signed zero.

### 5.2 Vertex key

`K(v)` is the 96-bit Morton interleave of `ord(x)`, `ord(y)`, `ord(z)`, most significant bit first, with `x` the most significant bit of each triple. It is held in a `u128`.

- `K(a) == K(b)` only if the vertices are bit-identical. This is the welding rule.
- Sorting by `K` gives a Z-order curve over the float key space. The grid is absolute, so it is stable across versions of a part. It is not uniform in millimetres (it follows float exponents), which is fine because cells are sized by triangle count, not by distance.

### 5.3 Triangle rotation

For a file triangle `(v0, v1, v2)` the three rotations are `(v0,v1,v2)`, `(v1,v2,v0)`, `(v2,v0,v1)`. Rotation preserves winding.

- The canonical triangle is the rotation whose key triple `(K(a), K(b), K(c))` is lexicographically smallest.
- `r ∈ {0,1,2}` is the number of left rotations applied. On ties, the smallest `r` is chosen. Ties only occur when rotations are bit-identical, so the choice does not affect output bytes.
- The first vertex `a` is the triangle's **anchor**.

### 5.4 Global order

All canonical triangles are sorted by `(K(a), K(b), K(c))`. Ties (exact duplicate triangles) are broken by original file index, so the sort is fully deterministic.

The position of a triangle in this order is its **canonical index** `c ∈ [0, n)`.

### 5.5 Geometry hash

```
geom_hash = BLAKE3(derive_key = "talosci mesh-cells-v1 geometry",
                   for each triangle in canonical order: a.x a.y a.z b.x b.y b.z c.x c.y c.z as raw f32 LE bits)
```

`geom_hash` depends only on the multiset of wound triangles. It does not depend on segmentation, file order, rotation, normals, attributes or header. Two layouts with equal `geom_hash` are the same geometry; `talos diff` reports that as "re-export, geometry identical".

---

## 6. Segmentation into cells

A **group** is a maximal run of consecutive canonical triangles that share the same anchor key. On a typical closed mesh a group holds about two triangles.

Constants (frozen for v1; a different value means a new codec version):

| Name | Value | Meaning |
|---|---|---|
| `MIN_TRIS` | 1024 | no natural cut before a cell reaches this size |
| `MASK` | `0x7FF` (11 bits) | natural cut probability 1/2048 per group |
| `MAX_TRIS` | 16384 | hard upper bound per cell |

Boundary hash for a group with anchor `a`:

```
H(a) = first 8 bytes (LE u64) of
       BLAKE3(derive_key = "talosci mesh-cells-v1 boundary", ord(a.x) ‖ ord(a.y) ‖ ord(a.z) as LE u32)
```

Walk the groups in order while building the current cell:

1. If the cell is non-empty and adding the group would exceed `MAX_TRIS`, close the cell first.
2. Else if the cell holds ≥ `MIN_TRIS` triangles and `H(a) & MASK == 0`, close the cell first.
3. Add the group. A single group larger than `MAX_TRIS` is split into consecutive pieces of `MAX_TRIS`.

Expected cell size is about 5k triangles (to be confirmed in M6). The cut decision depends only on the anchor vertex of the group and the running count, so inserting or removing triangles disturbs the cell they fall in and at most the cells up to the next natural cut, the same resynchronisation behaviour as FastCDC.

---

## 7. Binary formats

All integers are little-endian. `varint` is unsigned LEB128 in minimal form. `zigzag(i)` maps signed to unsigned as `(i << 1) ^ (i >> 63)`.

**Byte-shuffle** of an array of `m` values of width `w` bytes writes `w` planes of `m` bytes each: plane 0 holds the lowest byte of every value, plane `w−1` the highest.

### 7.1 GEOM blob (one chunk per cell)

Vertex table: the unique vertices referenced by the cell's triangles, sorted ascending by `K`.

```
"TMCG"                    4 bytes magic
version                   u8 = 1
reserved                  3 bytes = 0
vert_count                varint  (V)
tri_count                 varint  (T)
X planes                  4·V bytes  byte-shuffle of dx[i] = zigzag(ord(x[i]) − ord(x[i−1])), wrapping i32, ord(x[−1]) = 0
Y planes                  4·V bytes  same for y
Z planes                  4·V bytes  same for z
I0                        T varints  i0[t] − i0[t−1], with i0[−1] = 0   (non-negative by construction)
I1                        T varints  zigzag(i1[t] − i0[t])
I2                        T varints  zigzag(i2[t] − i0[t])
```

- `i0, i1, i2` are indices into the cell's vertex table for the canonical triangle `(a, b, c)`.
- `i0` is non-decreasing because triangles are sorted by anchor key and the vertex table is sorted by the same key.
- A given set of canonical triangles has exactly one valid GEOM encoding. That uniqueness is what makes the chunk hash a geometry identity.
- The delta-vs-XOR choice for the vertex planes is one of the items benchmarked in M6 before the format is frozen (§12).

Cells are self-contained: a vertex shared by triangles in two cells appears in both vertex tables. The overhead is limited to cell borders.

### 7.2 AUX section (one per cell, concatenated in cell order)

```
section_len               varint   bytes that follow in this section
tri_count                 varint   (T)
ROT                       ceil(T/4) bytes   2 bits per triangle, r value, low bits first
NRM planes                12·T bytes        byte-shuffle (w=4) of 3·T residual words, order nx,ny,nz per triangle
ATTR planes               2·T bytes         byte-shuffle (w=2) of T attribute u16 values
```

Per-triangle values are in canonical order. The normal residual word is `stored_bits XOR predicted_bits` (§8).

### 7.3 ORD section (one per cell, concatenated in cell order)

```
section_len               varint
tri_count                 varint   (T)
dest[0]                   varint   original file index of the cell's first canonical triangle
dest[t], t ≥ 1            varint   zigzag(dest[t] − dest[t−1])
```

`dest[c]` maps canonical index → position in the original file. Across the whole file it is a permutation of `[0, n)`.

### 7.4 HEAD blob (single chunk)

```
"TMCH"                    4 bytes magic
version                   u8 = 1
reserved                  3 bytes = 0
header                    80 bytes verbatim
declared_count            u32 verbatim
trailer_len               varint
trailer                   trailer_len bytes verbatim
```

### 7.5 Storage of the streams

- Each GEOM blob is written with one `ChunkStore::put` call. It is never passed through FastCDC.
- The AUX stream and the ORD stream are each written through the normal `raw-cdc` path (FastCDC, same parameters as files). Unchanged cells produce identical section bytes, so FastCDC can reuse those ranges across versions.
- HEAD is one chunk.
- All chunk hashes are BLAKE3 of the pre-Zstd bytes, as for every other chunk.

---

## 8. Normal prediction

Most exporters write a normal that is either zero or computed from the vertices. Storing only the difference from a prediction makes the normal stream nearly empty in the common case, while XOR keeps it exact in every case.

Predictors (the vertex order used is the **original file order**, after undoing the rotation):

| ID | Name | Definition |
|---|---|---|
| 0 | zero | `(+0.0, +0.0, +0.0)` |
| 1 | cross-f32 | all arithmetic in `f32` |
| 2 | cross-f64 | vertices widened exactly to `f64`, arithmetic in `f64`, result rounded to `f32` |

Exact evaluation order for predictors 1 and 2 (every operation is a separate IEEE-754 correctly rounded operation; no fused multiply-add):

```
e1 = v1 − v0                      (component-wise)
e2 = v2 − v0
c.x = (e1.y·e2.z) − (e1.z·e2.y)
c.y = (e1.z·e2.x) − (e1.x·e2.z)
c.z = (e1.x·e2.y) − (e1.y·e2.x)
len = sqrt(((c.x·c.x) + (c.y·c.y)) + (c.z·c.z))
if len == 0 or len is not finite: prediction = (+0.0, +0.0, +0.0)
else:                             prediction = (c.x/len, c.y/len, c.z/len)
```

- The encoder evaluates all three predictors over the whole file and picks the one with the most triangles whose residual is zero in all three components. Ties go to the lowest ID.
- One predictor per file, stored in `layout.normals.predictor`.
- Implementation rules: no `mul_add`, no fast-math flags, no SIMD reordering of the sum. Rust does not contract floating point on its own, so plain scalar code is sufficient.
- Add, subtract, multiply, divide and square root are correctly rounded under IEEE 754, so the prediction is bit-identical across platforms. This is checked by golden vectors in CI on x86-64 and ARM64 (§11.3), and backed up by the `content_hash` check on every decode.

If an exporter uses a formula none of the predictors match, residuals are non-zero low bits. The file still round-trips exactly; the AUX stream is just larger.

---

## 9. Encode and decode

### 9.1 Encode (`talos add`)

1. Read the file (mmap), compute `content_hash` with BLAKE3.
2. Check acceptance rules (§4.2). On failure, store `raw-cdc`.
3. Parse `n` records into arrays of raw `u32` words: normals, vertices, attributes.
4. For each triangle: compute the three vertex keys, choose the rotation, record `r`. (Parallel with rayon.)
5. Sort triangle indices by `(K(a), K(b), K(c), file_index)`. (Parallel sort.)
6. Compute `geom_hash` over the sorted sequence.
7. Segment into cells (§6). This pass is sequential and cheap.
8. Per cell, in parallel: build the vertex table, emit the GEOM blob, AUX section, ORD section and bbox.
9. Choose the normal predictor (needs one pass before step 8, or compute all three residual sets and keep the winner).
10. Detect `aux.mode = trivial` and `ord.mode = identity`.
11. **Verification gate:** decode from the in-memory blobs (§9.2) into a buffer, hash it, compare with `content_hash`. On mismatch, store `raw-cdc` with reason `roundtrip_mismatch` and log at warning level.
12. **Size gate:** if the total size of all codec blobs ≥ the original file size, store `raw-cdc` with reason `no_size_gain`.
13. Write chunks (GEOM per cell, AUX and ORD via FastCDC, HEAD), then the `Layout` object, then the `layouts` row. All writes go through the existing atomic paths; the layout row is written last so a crash leaves only unreferenced chunks for `talos gc`.
14. Compute `semantic_meta` from the same in-memory data (§10.3).

### 9.2 Decode (`talos checkout`, `talos hydrate`)

1. Load the layout; read and validate HEAD.
2. Create the output file with size `84 + 50·n + trailer_len` and mmap it. Write header, count and trailer.
3. Compute the canonical index offset of each cell from the prefix sum of `tri_count`.
4. Scan the AUX and ORD streams once to find the section offsets (length prefixes).
5. Per cell, in parallel:
   - decode GEOM into canonical triangles;
   - decode ROT, NRM residual, ATTR and `dest`;
   - for each triangle: undo the rotation (`file_v[(r+i) mod 3] = canon[i]`), compute the predicted normal, XOR with the residual, and write the 50-byte record at `84 + 50·dest[c]`.
6. Hash the finished file and compare with `content_hash`. On mismatch, delete the output and fail with a corruption error.

Cells write to disjoint records, so the parallel write needs no locking.

### 9.3 Decoder hardening

The decoder treats every blob as untrusted input:

- Check magic, version, and that every declared count fits in the remaining bytes **before** allocating.
- Reject non-minimal varints, `i0` that decreases, indices ≥ `vert_count`, vertex tables that are not strictly ascending by `K`, and triangles that are not in canonical order or not in canonical rotation.
- Sum of cell `tri_count` must equal `layout.triangle_count`.
- Every `dest` value must be `< n`, and each must be used exactly once (bitmap check).
- No panics on any input; all failures return a typed error.

---

## 10. Integration with the rest of Talos VCS

### 10.1 Code layout

```
crates/talos-core/src/
├── cas/                      # existing plan: FastCDC, Zstd, atomic chunk store
│   └── layout.rs             # NEW: Layout object, encoding enum, referenced_chunks()
├── mesh/                     # NEW: the codec
│   ├── mod.rs                # public API: encode(), decode(), inspect()
│   ├── key.rs                # ord(), Morton interleave, vertex key
│   ├── stl.rs                # binary STL frontend: detect, parse, write
│   ├── canon.rs              # rotation, global sort, geom_hash
│   ├── segment.rs            # groups, boundary hash, cell cuts
│   ├── cell.rs               # GEOM blob encode/decode
│   ├── aux.rs                # AUX section encode/decode
│   ├── ord.rs                # ORD section encode/decode
│   ├── head.rs               # HEAD blob encode/decode
│   ├── normals.rs            # predictors 0/1/2
│   ├── bits.rs               # varint, zigzag, byte-shuffle
│   ├── meta.rs               # semantic_meta from welded data
│   └── diff.rs               # cell-level and triangle-level set diff
└── geom/                     # existing plan: bbox/area/watertight, Hausdorff (consumes mesh::diff)
```

The codec talks to storage through two small traits, so it can be built and tested before the real CAS exists:

```rust
pub trait ChunkSink   { fn put(&mut self, bytes: &[u8]) -> Result<ChunkRef>;          // one chunk
                        fn put_stream(&mut self, bytes: &[u8]) -> Result<Vec<ChunkRef>>; } // FastCDC
pub trait ChunkSource { fn get(&self, hash: &Hash) -> Result<Vec<u8>>; }
```

Crates: `blake3`, `rayon`, `memmap2`, `serde`, `serde_json`, `thiserror`. Dev: `proptest`, `criterion`, `cargo-fuzz`.

### 10.2 Touch points in other commands

| Command | Change |
|---|---|
| `talos add` | Tries the mesh codec for eligible files; `--encoding raw-cdc` forces the plain path. |
| `talos checkout` / `hydrate` | Dispatch on `layout.encoding`. Reflink/hardlink from an unpacked cache is unaffected; the codec only replaces the "reassemble from chunks" step. |
| `talos status` | No change (uses `working_stat` and `content_hash`). |
| `talos diff` | Uses `mesh::diff` when both sides are `mesh-cells-v1` (§10.4); otherwise the full-mesh path. |
| `talos gc` | Marks chunks through `Layout::referenced_chunks()` for every encoding. |
| `talos push` / `pull` | No protocol change: chunks are chunks, layouts are objects, plus the `layouts/<content_hash>` pointer. |
| derivations | Keep using artifact IDs, which no longer depend on encoding (§3). |

New inspection commands:

```bash
talos mesh inspect <path|content_hash>   # encoding, cells, sizes per stream, predictor, fallback reason
talos mesh canonicalize <in.stl> <out.stl>  # rewrite in canonical order + rotation, predictor-1 normals, zero attrs
talos mesh verify <path|content_hash>    # decode and compare with content_hash
```

Config (`.talos/config.toml`):

```toml
[codec.mesh]
enabled = true
max_bytes = 2147483648
```

Segmentation constants are **not** configurable; they are part of the codec version.

### 10.3 Semantic metadata from the same pass

The codec already has welded vertices and indexed triangles in memory, so `semantic_meta` for `cad.stl` is computed there instead of in a second parser:

- `triangle_count`, `vertex_count` (welded), `bbox_min/max`
- `watertight`: every undirected edge is used by exactly two triangles, with opposite directions
- `surface_area`, `volume` (signed tetrahedron sum), `frontal_area` (projection, as already planned)
- `degenerate_triangle_count`, `duplicate_triangle_count`, `non_finite_vertex_count`

When a file falls back to `raw-cdc`, the same `stl.rs` parser and `meta.rs` still run if the file parses as binary STL.

### 10.4 Diff on top of cells

Given layouts A and B:

1. If `geom_hash` is equal: report "geometry identical". If `content_hash` differs, also report what changed (order, normals, header).
2. Otherwise compare the sets of GEOM chunk hashes. Cells present in both are identical triangle sets and are skipped.
3. Decode only the A-only and B-only cells. Merge-join their canonical triangles (already sorted) to get the exact `removed` and `added` triangle sets.
4. Report: counts of added/removed triangles, bbox of the change, share of cells reused.
5. Deviation statistics (the sampled Hausdorff in `geom/`): sample only the added and removed triangles, and measure distance to the other mesh through a BVH whose leaves are cells, using the per-cell bbox from the layout to prune and decoding cells on demand. Unchanged triangles have zero deviation by definition.
6. UI: export a per-triangle "changed" flag and deviation value for the heatmap.

Later, the server can send decoded cells (indexed geometry) straight to the browser instead of rebuilding an STL. That is noted here but is not part of this plan.

### 10.5 Canonical output from Talos's own tools

`talos mesh canonicalize` and the Phase 2 parametric wing generator write STL files that are already in canonical order, canonical rotation, predictor-1 normals and zero attributes. For those files `ord.mode = identity` and `aux.mode = trivial`, so pipeline outputs carry no presentation overhead at all.

---

## 11. Test plan

### 11.1 Unit tests

- `ord()` is a bijection on sampled and edge-case values, and preserves float order for non-NaN values.
- Morton interleave/de-interleave round trip; ordering of hand-built examples.
- Rotation choice, including two-equal and three-equal vertex cases.
- Varint, zigzag and byte-shuffle round trips; rejection of non-minimal varints.
- Each predictor against hand-computed values, including degenerate triangles.
- GEOM, AUX, ORD, HEAD encode → decode equality.

### 11.2 Property tests (`proptest`)

Generators produce meshes from 1 to about 50k triangles with a mix of: grids, random soups, exact duplicate triangles, degenerate triangles, `-0.0`, NaN with payloads, infinities, subnormals, random normals, random attribute bytes, random headers and trailers.

| Property | Statement |
|---|---|
| Round trip | `decode(encode(file)) == file` byte for byte |
| Order invariance | shuffling triangles and rotating vertices leaves every GEOM chunk hash and `geom_hash` unchanged |
| Presentation isolation | changing normals, attributes or header leaves every GEOM chunk hash unchanged |
| Locality | replacing `k` triangles changes at most `c·k + d` GEOM chunks (bound fixed after M6 measurements) |
| Determinism | encoding twice, single-threaded and multi-threaded, gives identical layouts |
| Uniqueness | any mutation of a GEOM blob that still decodes yields a different triangle set, or is rejected |
| Diff exactness | `mesh::diff` added/removed sets equal a brute-force multiset difference |

### 11.3 Golden fixtures (`tests/fixtures/mesh/`)

- A handful of small committed STL files (cube, sphere, parametric wing at two flap angles, one file with trailer bytes, one with colour attributes, one with zero normals).
- For each: the expected layout JSON, every chunk hash and `geom_hash`.
- CI runs these on Linux x86-64, Linux ARM64 and macOS ARM64. Any drift fails the build. This is the cross-platform determinism guard for the normal predictors and the sort.

### 11.4 Fuzzing (`cargo-fuzz`)

- Targets: `decode_geom`, `decode_aux`, `decode_ord`, `decode_head`, full `decode` with a fuzzed layout, and `stl::parse`.
- Requirements: no panic, no allocation beyond a bound derived from input length, no out-of-bounds write.
- Run for a fixed short budget in CI and longer locally before the format freeze.

### 11.5 Integration tests

- `talos add` → `talos checkout` in a fresh workspace reproduces the file; `talos mesh verify` passes.
- Forced `roundtrip_mismatch` (test hook) falls back to `raw-cdc` and still round-trips.
- Crash injection between chunk writes and layout write leaves a repo that `talos gc` cleans and where re-running `talos add` succeeds.
- Two commits of the parametric wing with a flap angle change: assert a minimum share of reused GEOM bytes (threshold set from M6 measurements, then locked as a regression test).
- Same mesh exported with shuffled triangle order: assert 100% GEOM reuse and equal `geom_hash`.
- GC keeps every chunk of a live `mesh-cells-v1` layout and removes those of a deleted one.

---

## 12. Benchmarks and format freeze

Corpus: the parametric wing at several resolutions (10k, 300k, 3M triangles), a few public-domain STL models, and one real FSAE part if a team allows it.

Measured with `criterion` and a small `talos mesh bench` harness:

| Metric | Compared against |
|---|---|
| Stored bytes per triangle, split by GEOM / AUX / ORD | `raw-cdc` + Zstd-3 of the same file |
| Reuse after a local edit (flap angle, endplate edit) | `raw-cdc` reuse for the same pair |
| Reuse after triangle shuffle | `raw-cdc` reuse for the same pair |
| Encode and decode throughput (MB/s of original file), 1 thread and all cores | plain FastCDC + Zstd throughput |
| Peak memory during encode | file size |
| Diff time for a local edit | full-mesh diff time |

Choices settled by these measurements **before** the v1 format is frozen:

1. Vertex plane transform: wrapping delta + zigzag (current spec) versus XOR with previous.
2. `MIN_TRIS` / `MASK` / `MAX_TRIS` values.
3. Whether the ORD stream is better delta-coded in canonical order (current spec) or in file order.

Working estimates to validate (not promises): roughly 10–16 stored bytes per triangle against 50 raw, of which ORD is up to about 2.5 bytes per triangle for files in arbitrary order and zero for canonical files.

After the freeze, any change to canonical rules, constants or blob formats is a new encoding name (`mesh-cells-v2`). Decoders for old versions stay in the codebase.

---

## 13. Milestones

Each milestone ends with passing tests and a commit. Hours are rough effort estimates.

| # | Milestone | Contents | Exit check | Est. |
|---|---|---|---|---|
| M0 | Prerequisites | Phase 0 scaffold; `ChunkSink`/`ChunkSource` traits with an in-memory implementation; `Layout` object and `layouts` table | traits compile; in-memory store round-trips bytes | 3 h |
| M1 | Keys and canonical form | `key.rs`, `stl.rs`, `canon.rs`, `geom_hash`, `bits.rs` | order-invariance property test on `geom_hash` passes | 5 h |
| M2 | Cells | `segment.rs`, `cell.rs`; first golden fixtures | GEOM round trip + order invariance of chunk hashes | 5 h |
| M3 | Full round trip | `normals.rs`, `aux.rs`, `ord.rs`, `head.rs`, `encode()`/`decode()`, verification gate, size gate, fallback | byte-exact round-trip property test passes on all generators | 7 h |
| M4 | Repo integration | real CAS behind the traits, `talos add`/`checkout`/`hydrate`/`gc` dispatch, `talos mesh inspect|verify|canonicalize`, PyO3 exposure | integration tests in §11.5 pass | 5 h |
| M5 | Diff | `mesh/diff.rs`, hook into `geom/` deviation sampling and `talos diff` JSON | diff-exactness property test; local-edit diff touches only changed cells | 5 h |
| M6 | Measure and freeze | benchmarks, fuzz targets, cross-platform golden CI, tune the three open choices, write `docs/spec/mesh-cells-v1.md` | spec published; format frozen; regression thresholds locked | 5 h |

Total is about 35 hours, roughly two extra weekends on top of the Phase 1 scope in `PLAN.md`. M1–M3 depend only on the in-memory store, so they can proceed in parallel with the CAS work.

---

## 14. Risks and limits

| Risk / limit | Effect | Handling |
|---|---|---|
| Whole-part rigid move or full re-tessellation | every cell changes; no reuse | accepted; diff falls back to full sampling. Reported clearly in `talos diff`. |
| ORD stream cost for arbitrarily ordered files | up to ~`log2(n)` bits per triangle | measured in M6; zero for canonical files; `talos mesh canonicalize` offered to users |
| Exporter normals match no predictor | larger AUX stream | still exact; add predictors in a later version if a common exporter shows up |
| Many small chunk files (one per cell) | filesystem overhead on very large meshes | acceptable for v1; pack files are a CAS-level follow-up, independent of the codec |
| In-memory encode | peak RAM of a few times the file size | `max_bytes` cap with `raw-cdc` fallback; external sort is a later option |
| Cross-platform float drift in predictors | decode mismatch | scalar IEEE-only code, golden vectors on two architectures, `content_hash` check on every decode |
| Phase 1 schedule grows by ~2 weekends | later public demo | M1–M3 are independent of the rest; if time runs short, ship Phase 1 with the codec behind `codec.mesh.enabled = false` and enable after M6 |
| Format mistakes found after freeze | need v2 | encoding is versioned per layout; layouts can be re-encoded without touching history (§3) |

Follow-ups after v1, in rough priority order: ASCII STL (only if a formatter can reproduce the text exactly, else stays `raw-cdc`), OBJ, byte-shuffle filter for CFD float fields, OpenFOAM `polyMesh`, serving decoded cells directly to the web viewer, pack files, out-of-core encode.
