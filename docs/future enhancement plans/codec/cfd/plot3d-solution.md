# PLOT3D solution

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/plot3d-solution` · **Names to test:** `.q`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_plot3d_solution.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require matching PLOT3D grid dimensions and a supported Q-file variant.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A two-block grid with different densities retains block-specific ranges.

### Reuse and related fixtures

- [PLOT3D grid](../cfd/plot3d-grid.md): Bind block and dimension IDs to the selected grid.

## Indexed result reader

Implement `cfd::fmt_plot3d_solution::inspect` against the pinned snapshot. Read per-block freestream header and conservative arrays for a documented dialect. Preserve nondimensional values; avoid deriving pressure without validated assumptions.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `blocks`, `mach`, `time`, `components`, `dimensions` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/plot3d-solution/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select density or momentum component and inspect one grid location.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `cfd::fmt_plot3d_solution::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A mismatched block size prevents mapping.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_plot3d_solution.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
