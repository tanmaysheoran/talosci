# eDrawings drawing

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/edrawings-drawing` · **Names to test:** `.edrw`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_edrawings_drawing.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a published drawing and validated page count.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two sheets and one markup appear on their respective pages.

### Reuse and related fixtures

- [eDrawings part](../native/edrawings-part.md): Share publisher permission checks before exposing any representation.

## Local document provider

Implement `native::fmt_edrawings_drawing::inspect` against the pinned snapshot. Read permitted sheet labels and page images via an authorized viewer integration. Keep markup layers distinct.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `sheets`, `page_sizes`, `markups`, `permissions` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/edrawings-drawing/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch pages and toggle published markups where allowed.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_edrawings_drawing::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A restricted sheet yields a permission message without exporting it.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_edrawings_drawing.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
