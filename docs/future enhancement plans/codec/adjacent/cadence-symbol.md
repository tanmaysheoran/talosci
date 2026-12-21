# Allegro symbol drawing

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `adjacent/cadence-symbol` · **Names to test:** `.dra`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/adjacent/fmt_cadence_symbol.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm Allegro drawing subtype and export release.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A four-pin footprint exposes four distinct pin IDs.

### Reuse and related fixtures

- [Cadence Allegro board](../adjacent/cadence-board.md): Use explicit design and component mappings for linked board features.

## Local document provider

Implement `adjacent::fmt_cadence_symbol::inspect` against the pinned snapshot. Use a permitted footprint report for origin, outline, assembly geometry, pins and padstack references. Preserve package and mechanical symbol roles.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `symbol_type`, `origin`, `pins`, `padstacks` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/adjacent/cadence-symbol/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Pick a pin and inspect its offset and padstack.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `adjacent::fmt_cadence_symbol::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Missing padstacks show pin positions without guessed copper.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/adjacent/test_fmt_cadence_symbol.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
