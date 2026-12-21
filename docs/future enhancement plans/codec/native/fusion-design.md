# Autodesk Fusion design

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/fusion-design` · **Names to test:** `.f3d`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_fusion_design.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a Fusion design archive confirmed by export metadata or translator.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A self-contained two-body design yields two bodies offline.

### Reuse and related fixtures

- [STEP Part 21](../cad/step.md): Reuse the optional tessellation and part-manifest contract for a validated neutral representation. Record the actual input type.

## Local document provider

Implement `native::fmt_fusion_design::inspect` against the pinned snapshot. Enumerate supported design components and saved bodies using an approved offline translator or source-bound STEP/graphics export. Keep cloud document IDs inert.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `design_name`, `components`, `bodies`, `external_ids` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/fusion-design/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a component and inspect its saved geometry and external dependencies.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_fusion_design::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A cloud-only dependency never triggers sign-in or download.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_fusion_design.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
