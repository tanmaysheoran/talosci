# Creo Parametric part

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/creo-part` · **Names to test:** `.prt`, `.prt.N`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_creo_part.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Recognize numeric revision suffixes only after .prt. Require Creo product evidence for shared names.
2. **Disambiguate.** Include competing fixtures from [Siemens NX part or assembly](../native/nx-part.md), [Abaqus part and assembly records](../fea/abaqus-part.md). Keep ties ambiguous.
3. **Write the positive test first.** With bracket.prt.2 and bracket.prt.10, requesting .2 always returns revision 2.

## Local document provider

Implement `native::fmt_creo_part::inspect` against the pinned snapshot. Use a Creo-compatible reader on the explicitly selected saved revision. Read model units, family-table instance, datums and solid bodies without regeneration.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `file_revision`, `model_version`, `instances`, `datums`, `bodies` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/creo-part/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a body and inspect the saved family member and datum planes.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_creo_part::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A nonnumeric .prt.tmp is not a revision.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_creo_part.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
