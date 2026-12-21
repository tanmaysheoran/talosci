# Creo neutral exchange

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/creo-neutral` · **Names to test:** `.neu`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_creo_neutral.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate a Pro/ENGINEER or Creo neutral export with the translator, excluding GAMBIT and Femap.
2. **Disambiguate.** Include competing fixtures from [Patran neutral packets](../fea/patran-neutral.md), [Femap neutral model](../fea/femap-neutral.md), [GAMBIT neutral mesh](../cfd/gambit.md). Keep ties ambiguous.
3. **Write the positive test first.** A solid and a separate sheet stay distinct.

### Reuse and related fixtures

- [Creo Parametric part](../native/creo-part.md): Share the revision-aware name parser and release matrix; never auto-select the newest saved member.

## Local document provider

Implement `native::fmt_creo_neutral::inspect` against the pinned snapshot. Read transferable geometry and assembly names, distinguishing surface imports from closed bodies; retain conversion warnings.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `producer`, `bodies`, `surfaces`, `components` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/creo-neutral/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a body or surface and inspect translator warnings.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_creo_neutral::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** GAMBIT CONTROL INFO is routed away.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_creo_neutral.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
