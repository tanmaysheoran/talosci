# Legacy VTK

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/vtk-legacy` · **Names to test:** `.vtk`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_vtk_legacy.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a VTK DataFile header, ASCII/BINARY and DATASET declaration.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A single tetrahedron emits four surface triangles and one cell scalar.

## Geometry and topology

Implement `cfd::fmt_vtk_legacy::inspect` against the pinned snapshot. Dispatch the declared dataset type. Read big-endian binary arrays or ASCII tokens, account for legacy versus newer cell arrays and associate POINT_DATA and CELL_DATA separately.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `version`, `dataset_type`, `points`, `cells`, `arrays` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/vtk-legacy/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch point and cell arrays and inspect original IDs.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cfd::fmt_vtk_legacy::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Inconsistent tuple counts disable that array.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_vtk_legacy.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
