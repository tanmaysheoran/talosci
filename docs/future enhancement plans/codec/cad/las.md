# LAS point cloud

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/las` · **Names to test:** `.las`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_las.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate LASF, version, header size, point format and data offset. Exclude compressed point streams.
2. **Disambiguate.** Include competing fixtures from [LAZ compressed points](../cad/laz.md). Keep ties ambiguous.
3. **Write the positive test first.** X integer 42 with scale 0.01 and offset 100 produces X=100.42.

## Spatial samples

Implement `cad::fmt_las::inspect` against the pinned snapshot. Read legacy or extended counts, coordinate scales/offsets and CRS records. Stream fixed-length points, applying integer scaling once and retaining classifications.

Stream points with checked record sizes. Apply scale and pose once in double precision, shift to a local origin for display and keep source point identifiers. Bound each spatial bucket deterministically.

Return `version`, `point_format`, `point_count`, `crs`, `scale`, `offset`, `bounds` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/las/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter ground points and inspect original coordinates and return numbers.

Show the sampled fraction and original coordinate on pick. Preserve CRS metadata and keep unknown coordinate systems separate.

Implement `cad::fmt_las::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original quantization, record extras and coordinate metadata. Never replace the scan with an exported point subset. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Reject records extending beyond the file or shorter than their versioned base size.
- **Boundary case:** Use a large origin with points separated by 1 mm. Both must remain distinguishable after display-origin shifting.
- **Integration:** add `tests/integration/formats/cad/test_fmt_las.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
