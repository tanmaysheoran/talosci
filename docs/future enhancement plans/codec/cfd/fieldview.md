# FieldView unstructured dataset

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/fieldview` · **Names to test:** `.ftv`, `.fvb`, `.uns`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_fieldview.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require documented FIELDVIEW framing or confirmed translator role. Treat suffix variants as candidates.
2. **Disambiguate.** Include competing fixtures from [Ansys ICEM CFD unstructured domain file](../ansys/icem-unstructured-mesh.md). Keep ties ambiguous.
3. **Write the positive test first.** Two boundary IDs on one grid remain distinct.

## Indexed result reader

Implement `cfd::fmt_fieldview::inspect` against the pinned snapshot. Use the versioned FieldView reader to enumerate grids, boundary tables, node variables and separate result links. Verify grid IDs before joining.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `version`, `grids`, `boundaries`, `variables` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/fieldview/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a grid and color its boundaries by variable.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `cfd::fmt_fieldview::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** ICEM .uns without FieldView structure stays outside this reader.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_fieldview.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
