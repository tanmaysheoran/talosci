# STAR-CCM+ companion candidate

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/star-companion` · **Names to test:** `.ccmp`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_star_companion.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Treat .ccmp as unverified until a release-specific producer and role are established. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two known exports with one changed reference show the expected single edge change in fixtures.

### Reuse and related fixtures

- [STAR-CCM+ CCMIO exchange](../cfd/star-ccm.md): Use the CCMIO path only for a confirmed exported representation.

## Local document provider

Implement `cfd::fmt_star_companion::inspect` against the pinned snapshot. Collect the export dialog settings and a matched report. Determine if data are packaged, indexed or external; publish only fields supported by both the report and fixture.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `producer`, `release`, `role`, `linked_assets` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/star-companion/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Inspect verified asset relationships and select a linked dataset.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `cfd::fmt_star_companion::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A same-stem .sim is insufficient evidence.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_star_companion.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
