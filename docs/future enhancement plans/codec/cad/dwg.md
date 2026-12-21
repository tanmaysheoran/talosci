# AutoCAD DWG

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/dwg` · **Names to test:** `.dwg`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_dwg.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check a known AC10xx release code and require a reader-confirmed drawing role.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Model space plus two layouts exposes both paper tabs and one model view.

## Local document provider

Implement `cad::fmt_dwg::inspect` against the pinned snapshot. Use an approved DWG reader with a documented release matrix; extract layouts, layer visibility, block handles and xref edges. Use embedded preview only when vector access is unavailable.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `release`, `layouts`, `layers`, `blocks`, `xrefs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/dwg/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch layouts and inspect a selected entity handle and owning layer.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `cad::fmt_dwg::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A template renamed DWG remains role-uncertain when the reader cannot distinguish it.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/cad/test_fmt_dwg.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
