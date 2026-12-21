# ACIS SAB

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/acis-binary` · **Names to test:** `.sab`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_acis_binary.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require binary ACIS recognition by an approved release-aware reader.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A SAT/SAB export pair has identical body count and source-unit bounds.

### Reuse and related fixtures

- [ACIS SAT](../cad/acis-text.md): Share ACIS body and topology mapping after import.

## Local document provider

Implement `cad::fmt_acis_binary::inspect` against the pinned snapshot. Use a local ACIS-compatible import adapter to enumerate entity classes and modeler units. Convert only display geometry; preserve model tolerance and unsupported entities.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `sab_version`, `modeler`, `units`, `bodies`, `unsupported_entities` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/acis-binary/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle body visibility and inspect tolerance per imported shape.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `cad::fmt_acis_binary::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unknown tagged record stops that branch with a version warning.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/cad/test_fmt_acis_binary.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
