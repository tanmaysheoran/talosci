# SU2 mesh

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/su2` · **Names to test:** `.su2`, `.mesh`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_su2.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require NDIME, NELEM and NPOIN records and corroborate marker syntax. Treat .mesh as a candidate only.
2. **Disambiguate.** Include competing fixtures from [MFEM mesh](../cfd/mfem.md). Keep ties ambiguous.
3. **Write the positive test first.** One 2D triangle with three wall edges yields one cell and three boundary segments.

## Geometry and topology

Implement `cfd::fmt_su2::inspect` against the pinned snapshot. Read VTK-style cell type codes with type-specific node counts, optional point IDs and MARKER_TAG blocks. Preserve 2D coordinates independently of padded display Z.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `dimension`, `points`, `cells`, `markers`, `element_types` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/su2/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a boundary marker and inspect its elements.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cfd::fmt_su2::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An element with the wrong arity is rejected.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_su2.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
