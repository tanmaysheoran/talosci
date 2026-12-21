# Adams View database

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/adams-database` · **Names to test:** `.bin`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_adams_database.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require explicit Adams database provenance and compatible reader confirmation.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** One verified model with two joints yields two edges.

### Reuse and related fixtures

- [Adams solver model](../fea/adams-model.md): Retain part and marker IDs and source coordinate frames for the corresponding model.

## Local document provider

Implement `fea::fmt_adams_database::inspect` against the pinned snapshot. Read a passive inventory or linked ADM export for model names, units, bodies and joints. Never infer ownership from .bin.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `models`, `bodies`, `joints`, `units` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/adams-database/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Expand model definitions and inspect joint graphs.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `fea::fmt_adams_database::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Arbitrary binaries stay unclaimed.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/fea/test_fmt_adams_database.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
