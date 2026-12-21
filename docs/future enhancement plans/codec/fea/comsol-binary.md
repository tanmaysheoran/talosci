# COMSOL binary mesh

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/comsol-binary` · **Names to test:** `.mphbin`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_comsol_binary.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a version-confirmed COMSOL binary Mesh object.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Paired text and binary exports yield matching connectivity.

### Reuse and related fixtures

- [COMSOL text mesh](../fea/comsol-text.md): Share mesh index-base and entity mapping for supported representations.

## Geometry and topology

Implement `fea::fmt_comsol_binary::inspect` against the pinned snapshot. Use a supported binary mesh adapter or validated mphtxt export. Compare dimensions, element order and selection IDs against the source inventory.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `version`, `dimension`, `vertices`, `element_types`, `selections` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/comsol-binary/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle mesh selections and inspect cell order.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `fea::fmt_comsol_binary::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unsupported object type stays metadata-only.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/fea/test_fmt_comsol_binary.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
