# Autodesk Inventor drawing

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/inventor-drawing` · **Names to test:** `.idw`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_inventor_drawing.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm an Inventor drawing document before reading sheets.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** One sheet with two projections of one model exposes two views.

### Reuse and related fixtures

- [AutoCAD DXF](../cad/dxf.md): Reuse paper coordinate transforms and the sheet payload for explicit drawing exports.
- [Autodesk Inventor part](../native/inventor-part.md): Share unit normalization and the supported Inventor document interface.

## Local document provider

Implement `native::fmt_inventor_drawing::inspect` against the pinned snapshot. Use saved drawing metadata and a bound page export for sheets, drawing views, parts lists and model links. Keep referenced model state names.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `sheets`, `views`, `parts_lists`, `model_states` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/inventor-drawing/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a parts-list row to locate matching saved views.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_inventor_drawing::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Unrelated IDW documents must remain ambiguous.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_inventor_drawing.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
