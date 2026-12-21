# COMSOL text mesh

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/comsol-text` · **Names to test:** `.mphtxt`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_comsol_text.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate COMSOL serialization version and Mesh object tags.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A one-based three-node triangle maps to indices 0,1,2.

## Geometry and topology

Implement `fea::fmt_comsol_text::inspect` against the pinned snapshot. Read spatial dimension, lowest mesh vertex index, coordinates and element type blocks. Convert connectivity using the declared origin and retain geometric entity IDs.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `dimension`, `index_origin`, `vertices`, `element_types`, `entities` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/comsol-text/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter domains and inspect boundary elements.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `fea::fmt_comsol_text::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An out-of-range domain element is flagged.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/fea/test_fmt_comsol_text.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
