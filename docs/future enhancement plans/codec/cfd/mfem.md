# MFEM mesh

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/mfem` · **Names to test:** `.mesh`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_mfem.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require the MFEM mesh version line and dimension/elements sections.
2. **Disambiguate.** Include competing fixtures from [SU2 mesh](../cfd/su2.md). Keep ties ambiguous.
3. **Write the positive test first.** Two triangles with different attributes have two selectable domains.

## Geometry and topology

Implement `cfd::fmt_mfem::inspect` against the pinned snapshot. Parse geometry type codes, domain and boundary attributes and vertex arrays. Gate curved nodes on a supported finite element collection.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `dimension`, `elements`, `boundaries`, `attributes`, `order` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/mfem/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle boundary attributes and display curved versus linear approximation.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cfd::fmt_mfem::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A SU2 NDIME header excludes this reader.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_mfem.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
