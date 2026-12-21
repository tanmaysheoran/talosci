# EnSight geometry

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/ensight-geometry` · **Names to test:** `.geo`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_ensight_geometry.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require case reference or validated EnSight node/element ID declarations and part blocks.
2. **Disambiguate.** Include competing fixtures from [Gmsh geometry script](../cfd/gmsh-source.md). Keep ties ambiguous.
3. **Write the positive test first.** Two parts both containing node 1 produce qualified node picks.

### Reuse and related fixtures

- [EnSight case](../cfd/ensight-case.md): Honor case-declared part and timestep mappings.

## Geometry and topology

Implement `cfd::fmt_ensight_geometry::inspect` against the pinned snapshot. Separate ASCII, C Binary and Fortran Binary via framing. Decode part IDs, node labels and typed element blocks; retain assign versus given numbering.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `encoding`, `parts`, `nodes`, `element_types` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/ensight-geometry/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a part and inspect original element labels.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cfd::fmt_ensight_geometry::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Gmsh Point syntax excludes EnSight.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_ensight_geometry.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
