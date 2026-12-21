# SOLIDWORKS drawing template

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/solidworks-drawing-template` · **Names to test:** `.drwdot`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_solidworks_drawing_template.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Distinguish a drawing template from a sheet format by its document role.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A two-preset template reports both sizes and a single shared standard.

### Reuse and related fixtures

- [SOLIDWORKS part](../native/solidworks-part.md): Share the Document Manager capability check and configuration keys. Test the requested document type independently.
- [SOLIDWORKS sheet format](../native/solidworks-sheet-format.md): Resolve format links without instantiating or saving a drawing.

## Local document provider

Implement `native::fmt_solidworks_drawing_template::inspect` against the pinned snapshot. Read sheet presets, projection, annotations, dimension standard and linked slddrt names from supported metadata or export.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `sheet_presets`, `standard`, `projection`, `sheet_format_refs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/solidworks-drawing-template/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch presets and inspect standard, projection and linked border.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_solidworks_drawing_template::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing sheet format leaves the preset visible without a fabricated border.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_solidworks_drawing_template.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
