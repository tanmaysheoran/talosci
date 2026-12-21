# ACIS SAT

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/acis-text` · **Names to test:** `.sat`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_acis_text.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate the numeric SAT header, product information and versioned entity delimiters.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A closed block yields one body and six faces in the provider reference.

## Local document provider

Implement `cad::fmt_acis_text::inspect` against the pinned snapshot. Read header scale and tolerances when defined. Index body, lump, shell and face records and references without interpreting embedded kernel code. Request optional ACIS faceting for curved surfaces.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `sat_version`, `scale`, `tolerance`, `bodies`, `shells` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/acis-text/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Expand body to shell and inspect associated faces.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `cad::fmt_acis_text::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A dangling shell reference produces a partial structure, no volume estimate.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/cad/test_fmt_acis_text.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
