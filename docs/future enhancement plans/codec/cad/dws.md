# Drawing standards

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/dws` · **Names to test:** `.dws`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_dws.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Use DWG-compatible framing and a documented standards export role.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two standard layers with different linetypes yield two distinct rows.

### Reuse and related fixtures

- [AutoCAD DWG](../cad/dwg.md): Use the same release-aware provider and document table reader.

## Local document provider

Implement `cad::fmt_dws::inspect` against the pinned snapshot. Read standards layer, linetype, text and dimension style tables with an approved reader. Preserve inherited values separately from explicit ones.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `layers`, `linetypes`, `text_styles`, `dimension_styles` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/dws/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter standards by property and inspect an individual style sample.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `cad::fmt_dws::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing linetype dependency leaves the affected swatch unrendered.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/cad/test_fmt_dws.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
