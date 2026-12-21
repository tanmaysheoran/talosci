# Cadence Allegro board

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `adjacent/cadence-board` · **Names to test:** `.brd`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/adjacent/fmt_cadence_board.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require Cadence board confirmation. Route EAGLE XML and other board formats away.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A via connecting two signal layers preserves its span.

## Local document provider

Implement `adjacent::fmt_cadence_board::inspect` against the pinned snapshot. Read board stack, package placements, padstacks and routed nets via a permitted passive export. Preserve source layer and net aliases.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `release`, `stackup`, `packages`, `nets`, `padstacks` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/adjacent/cadence-board/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle routing layers and select a package pin.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `adjacent::fmt_cadence_board::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A plain EAGLE XML board is never labeled Allegro.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/adjacent/test_fmt_cadence_board.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
