# Creo sketch section

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/creo-section` · **Names to test:** `.sec`, `.sec.N`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_creo_section.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a saved sketch-section role and supported release.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Four edges and one construction line show four with construction hidden.

### Reuse and related fixtures

- [Creo Parametric part](../native/creo-part.md): Share the revision-aware name parser and release matrix; never auto-select the newest saved member.

## Local document provider

Implement `native::fmt_creo_section::inspect` against the pinned snapshot. Read planar curves, construction status and constraint references via an approved section export. Preserve the sketch coordinate frame.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `plane`, `curves`, `constraints`, `construction_count` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/creo-section/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle construction lines and pick constrained entities.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_creo_section::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unsolved constraint is displayed without solving it.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_creo_section.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
