# 3ds Max scene

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/3ds-max` · **Names to test:** `.max`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_3ds_max.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a 3ds Max scene role before claiming .max; compare Maxwell project evidence.
2. **Disambiguate.** Include competing fixtures from [Ansoft Maxwell legacy project candidate](../ansys/maxwell-legacy.md). Keep ties ambiguous.
3. **Write the positive test first.** Two instances with one material give two picks and one shared material.

## Local document provider

Implement `native::fmt_3ds_max::inspect` against the pinned snapshot. Use a licensed passive translator or bound FBX export for saved geometry, node transforms and layer names. Disable startup macros and modifiers that require execution.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `release`, `nodes`, `layers`, `materials`, `external_assets` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/3ds-max/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Isolate a layer and inspect instancing and material slots.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_3ds_max::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An electronics project with the same suffix is not a scene.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_3ds_max.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
