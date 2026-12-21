# OrCAD Capture design

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `adjacent/orcad` · **Names to test:** `.dsn`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/adjacent/fmt_orcad.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm Capture design type, excluding text SPECCTRA interchange.
2. **Disambiguate.** Include competing fixtures from [SPECCTRA design interchange](../adjacent/specctra.md). Keep ties ambiguous.
3. **Write the positive test first.** Two pages sharing a named port expose one cross-page relation.

### Reuse and related fixtures

- [Cadence Allegro board](../adjacent/cadence-board.md): Use explicit design and component mappings for linked board features.

## Local document provider

Implement `adjacent::fmt_orcad::inspect` against the pinned snapshot. Obtain hierarchy, pages, part references and nets from a supported static design report. Link sheet symbols to source pages.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `release`, `schematics`, `pages`, `parts`, `nets` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/adjacent/orcad/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Navigate pages and follow hierarchical ports.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `adjacent::fmt_orcad::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A SPECCTRA pcb root excludes Capture.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/adjacent/test_fmt_orcad.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
