# AFLR3 UGRID

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/ugrid` · **Names to test:** `.ugrid`, `.b8.ugrid`, `.lb8.ugrid`, `.b4.ugrid`, `.lb4.ugrid`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_ugrid.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match complete suffixes and validate seven counts with exact binary sizes or documented ASCII grammar.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Equivalent big- and little-endian grids return equal counts and bounds on raw and optimized storage.

## Geometry and topology

Implement `cfd::fmt_ugrid::inspect` against the pinned snapshot. Reuse mesh/ugrid.rs for supported binary profiles. Read coordinates, surface triangles/quads, tags and volume connectivity. Provide a bounded raw inspection path independent of ugrid-v1 eligibility.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `byte_order`, `precision`, `points`, `triangles`, `quads`, `volume_counts`, `tags` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/ugrid/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter by boundary tag and inspect original face IDs.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cfd::fmt_ugrid::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Retain `ugrid-v1` cost gating, endian and precision checks, `raw-cdc` fallback and the existing `ugrid` integration suite. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Contradictory width or byte-order hints fail without allocating from implausible counts.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_ugrid.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
