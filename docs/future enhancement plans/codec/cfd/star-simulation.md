# STAR-CCM+ simulation

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/star-simulation` · **Names to test:** `.sim`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_star_simulation.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Keep historical mesh.starccm labels. Require STAR-CCM+ simulation evidence against NX Simcenter.
2. **Disambiguate.** Include competing fixtures from [Simcenter simulation](../native/nx-simulation.md). Keep ties ambiguous.
3. **Write the positive test first.** Two regions sharing an interface show two region IDs and one relation.

### Reuse and related fixtures

- [STAR-CCM+ CCMIO exchange](../cfd/star-ccm.md): Use the CCMIO path only for a confirmed exported representation.

## Local document provider

Implement `cfd::fmt_star_simulation::inspect` against the pinned snapshot. Use a supported passive reader or a source-bound export of regions, continua, reports, scenes and meshes. Disable Java macros and server connections.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `release`, `regions`, `continua`, `reports`, `scenes` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/star-simulation/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a region and inspect its saved scene and boundary list.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `cfd::fmt_star_simulation::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An NX .sim returns a competing role despite its historical label.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_star_simulation.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
