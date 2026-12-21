# JT product visualization

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/jt` · **Names to test:** `.jt`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_jt.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate the version header, byte order and table of contents against the JT profile.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A two-LOD part keeps one occurrence ID when triangle counts change.

## Local document provider

Implement `cad::fmt_jt::inspect` against the pinned snapshot. Use a JT Open compatible reader; traverse logical scene graph occurrences and transforms. Select tessellated shape segments by level of detail before considering precise geometry.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `version`, `segments`, `occurrences`, `lod_levels`, `has_brep` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/jt/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Change detail level on a selected occurrence and display the active representation.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `cad::fmt_jt::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Out-of-range segment offsets disable that representation only.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/cad/test_fmt_jt.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
