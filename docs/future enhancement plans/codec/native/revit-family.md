# Revit family

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/revit-family` · **Names to test:** `.rfa`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_revit_family.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a Revit family document role.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two window widths retain distinct parameter sets.

### Reuse and related fixtures

- [Revit project](../native/revit-project.md): Share the release and document capability lookup without opening a central project.

## Local document provider

Implement `native::fmt_revit_family::inspect` against the pinned snapshot. Read family category, type catalog, dimensional parameters and connector definitions via a saved export. Retain type-versus-instance distinctions.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `family`, `category`, `types`, `parameters`, `connectors` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/revit-family/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch published types and inspect dimension overrides.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_revit_family::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A formula-driven unpublished size remains unevaluated.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_revit_family.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
