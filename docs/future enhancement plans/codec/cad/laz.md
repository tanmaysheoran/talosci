# LAZ compressed points

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/laz` · **Names to test:** `.laz`, `.las`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_laz.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require LAS framing and LASzip compression evidence regardless of suffix.
2. **Disambiguate.** Include competing fixtures from [LAS point cloud](../cad/las.md). Keep ties ambiguous.
3. **Write the positive test first.** A lossless LAS/LAZ pair gives identical integer coordinates and counts.

### Reuse and related fixtures

- [LAS point cloud](../cad/las.md): Share the display-origin and point sampling contract. Decode source positions in the owning reader.

## Spatial samples

Implement `cad::fmt_laz::inspect` against the pinned snapshot. Use an optional LAZ-capable reader to stream bounded blocks; reuse LAS coordinate/CRS logic after decoding. Validate expanded point counts.

Stream points with checked record sizes. Apply scale and pose once in double precision, shift to a local origin for display and keep source point identifiers. Bound each spatial bucket deterministically.

Return `las_version`, `compressor`, `point_count`, `crs`, `bounds` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/laz/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a spatial sample and color by classification or height.

Show the sampled fraction and original coordinate on pick. Preserve CRS metadata and keep unknown coordinate systems separate.

Implement `cad::fmt_laz::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original quantization, record extras and coordinate metadata. Never replace the scan with an exported point subset. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A damaged chunk table never yields a complete point count claim.
- **Boundary case:** Use a large origin with points separated by 1 mm. Both must remain distinguishable after display-origin shifting.
- **Integration:** add `tests/integration/formats/cad/test_fmt_laz.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
