# STAR-CCM+ CCMIO exchange

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/star-ccm` · **Names to test:** `.ccm`, `.ccmg`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_star_ccm.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate CCMIO entity organization through a compatible reader. Generic ADF is insufficient.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two partitions sharing a mapped interface do not duplicate the exterior face.

## Geometry and topology

Implement `cfd::fmt_star_ccm::inspect` against the pinned snapshot. Read states, processors, vertex maps, face-cell connectivity and boundary entities. Merge partitions only with declared global IDs.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `states`, `processors`, `vertices`, `cells`, `boundaries` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/star-ccm/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter by processor and inspect boundary connectivity.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cfd::fmt_star_ccm::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Missing vertex maps leave partitions separate.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_star_ccm.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
