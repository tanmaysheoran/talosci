# SOLIDWORKS sketch block

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/solidworks-block` · **Names to test:** `.sldblk`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_solidworks_block.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm a sketch block export and supported version.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A circle at (2,3) relative to the origin keeps that center on zoom.

### Reuse and related fixtures

- [AutoCAD DXF](../cad/dxf.md): Reuse paper coordinate transforms and the sheet payload for explicit drawing exports.
- [SOLIDWORKS part](../native/solidworks-part.md): Share the Document Manager capability check and configuration keys. Test the requested document type independently.

## Local document provider

Implement `native::fmt_solidworks_block::inspect` against the pinned snapshot. Read block name, definition origin, line and arc entities and attributes via a passive translator or paired DXF export. Keep insertion transform separate.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `block_name`, `base_point`, `entities`, `attributes` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/solidworks-block/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Pick an entity in the block plane and display its offset from the insertion origin.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_solidworks_block::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A dangling attribute anchor remains a table entry without an invented coordinate.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_solidworks_block.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
