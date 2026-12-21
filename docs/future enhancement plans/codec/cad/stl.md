# STL surface

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/stl` · **Names to test:** `.stl`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_stl.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Test binary count against 84 + 50 × count with checked arithmetic before trying ASCII facet grammar. Binary headers can begin with solid.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** An ASCII and a binary tetrahedron both yield four triangles with identical bounds.

## Geometry and topology

Implement `cad::fmt_stl::inspect` against the pinned snapshot. Reuse mesh/stl.rs and mesh/preview.rs. For ASCII, stream facet, outer loop and exactly three finite vertex records; retain solids, winding and normal provenance. Derive units only from explicit context.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `encoding`, `triangles`, `solids`, `bounds`, `degenerate_faces` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/stl/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Orbit and inspect normals or degenerate facets; distinguish full bounds from sampled bounds.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cad::fmt_stl::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Preserve existing `mesh-cells-v1` binary eligibility, `MeshSemanticMeta`, `raw-cdc` fallback and `mesh_golden` vectors. ASCII parsing adds no new binary writer. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Header solid with valid binary length stays binary. A fourth ASCII vertex invalidates that facet.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cad/test_fmt_stl.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
