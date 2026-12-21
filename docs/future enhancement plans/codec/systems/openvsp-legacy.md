# Legacy Vehicle Sketch Pad

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `systems/openvsp-legacy` · **Names to test:** `.vsp`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/systems/fmt_openvsp_legacy.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require historical VSP project evidence and a compatible importer.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A legacy wing and tail export preserve two component names.

### Reuse and related fixtures

- [OpenVSP 3 model](../systems/openvsp.md): Check the translated component hierarchy against the native catalog.

## Local document provider

Implement `systems::fmt_openvsp_legacy::inspect` against the pinned snapshot. Keep the historical reader separate from VSP3. Inventory component types and source dimensions via an approved read-only export; compare translation warnings with the original model.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `release`, `components`, `dimensions`, `translation_warnings` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/systems/openvsp-legacy/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a component to inspect conversion coverage and any matched surface.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `systems::fmt_openvsp_legacy::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unrelated .vsp file remains generic.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/systems/test_fmt_openvsp_legacy.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
