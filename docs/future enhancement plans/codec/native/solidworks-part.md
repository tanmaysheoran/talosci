# SOLIDWORKS part

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/solidworks-part` · **Names to test:** `.sldprt`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_solidworks_part.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Preserve cad.solidworks. Confirm part role with document type and supported save version. Generic compound-file framing is insufficient.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Save a plate with thin and thick configurations at 2 and 4 mm. Selecting thick updates the reported bound to 4 mm; no source or configuration change is written.

### Reuse and related fixtures

- [STEP Part 21](../cad/step.md): Reuse the optional tessellation and part-manifest contract for a validated neutral representation. Record the actual input type.

## Local document provider

Implement `native::fmt_solidworks_part::inspect` against the pinned snapshot. Use SOLIDWORKS Document Manager with a user-provided key for configuration names, custom properties and available previews. Obtain body tessellation only via a separately approved translator or a source-bound neutral export. Keep suppressed bodies and derived configurations distinct.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `save_version`, `configurations`, `active_configuration`, `body_count`, `materials`, `custom_properties` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/solidworks-part/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a configuration, isolate its bodies and inspect material provenance. Mark cached raster previews with their configuration and never show one as a live solid.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_solidworks_part::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A future release or unavailable geometry license keeps proven properties and disables body selection. Reject a renamed spreadsheet compound file.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_solidworks_part.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
