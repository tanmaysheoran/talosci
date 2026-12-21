# SOLIDWORKS drawing

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/solidworks-drawing` · **Names to test:** `.slddrw`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_solidworks_drawing.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm drawing type, save release and sheet catalog independently of linked model availability.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A two-sheet drawing with 1:1 and 1:2 views maps both to the same model without halving its physical dimensions.

### Reuse and related fixtures

- [SOLIDWORKS part](../native/solidworks-part.md): Share the Document Manager capability check and configuration keys. Test the requested document type independently.
- [SOLIDWORKS assembly](../native/solidworks-assembly.md): Reuse occurrence-path, suppression and transform contracts across native product structures.
- [SOLIDWORKS sheet format](../native/solidworks-sheet-format.md): Resolve format links without instantiating or saving a drawing.

## Local document provider

Implement `native::fmt_solidworks_drawing::inspect` against the pinned snapshot. Use the permitted document API for sheets, referenced model configurations and cached images. Request vector or raster pages from a passive translator or a source-bound PDF export. Retain projection, drawing scale and paper coordinates separately from model units.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `sheets`, `paper_sizes`, `view_scales`, `model_refs`, `configurations` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/solidworks-drawing/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch sheets, zoom into the title block and select views to show their model dependencies. Disable physical measurements for uncalibrated images.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_solidworks_drawing::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A deleted referenced configuration leaves the last saved sheet visibly marked stale; no automatic rebuild.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_solidworks_drawing.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
