# PLOT3D grid

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/plot3d-grid` · **Names to test:** `.g`, `.xyz`, `.p3d`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_plot3d_grid.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate block counts and coordinate lengths for an explicit ASCII, stream or Fortran record profile. Reject ambiguous point lists.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A 2 × 2 × 2 grid with one blanked node reports eight points and one mask.

## Geometry and topology

Implement `cfd::fmt_plot3d_grid::inspect` against the pinned snapshot. Infer a unique dimension, precision, byte-order and blanking combination using exact lengths. Read component-major coordinates per block and preserve IBLANK masks.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `blocks`, `dimensions`, `precision`, `byte_order`, `blanking` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/plot3d-grid/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch blocks and inspect an i/j/k plane and blanked points.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cfd::fmt_plot3d_grid::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Two fitting endian interpretations require a declared profile.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_plot3d_grid.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
