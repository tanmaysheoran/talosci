# CATIA drawing

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/catia-drawing` · **Names to test:** `.CATDrawing`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_catia_drawing.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm drawing role with a release-compatible provider.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A title border is visible only with background enabled.

### Reuse and related fixtures

- [AutoCAD DXF](../cad/dxf.md): Reuse paper coordinate transforms and the sheet payload for explicit drawing exports.

## Local document provider

Implement `native::fmt_catia_drawing::inspect` against the pinned snapshot. Read saved sheets, background views, scale, projection and generative links; use a bound vector export for exact page display.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `sheets`, `backgrounds`, `scales`, `generative_refs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/catia-drawing/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch between background and working views.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_catia_drawing::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A broken generative link keeps the saved page marked stale.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_catia_drawing.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
