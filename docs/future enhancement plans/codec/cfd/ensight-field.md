# EnSight element variable

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/ensight-field` · **Names to test:** `.els`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_ensight_field.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a case VARIABLE declaration specifying this file and element association. Extension is conventional only.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two elements with values 1 and 4 retain distinct colors.

### Reuse and related fixtures

- [EnSight case](../cfd/ensight-case.md): Honor case-declared part and timestep mappings.

## Indexed result reader

Implement `cfd::fmt_ensight_field::inspect` against the pinned snapshot. Read per-part and element-type blocks in geometry order. Attach scalars to the actual element map and keep undefined sentinels separate.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `variable`, `part_ids`, `association`, `components`, `missing_count` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/ensight-field/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Pick an element and display its source variable value.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `cfd::fmt_ensight_field::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An orphan variable has no spatial overlay.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_ensight_field.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
