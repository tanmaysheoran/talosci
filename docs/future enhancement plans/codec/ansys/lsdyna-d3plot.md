# Ansys LS-DYNA d3plot binary state database

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/lsdyna-d3plot` · **Names to test:** `d3plot`, `d3plot[0-9]*`, `.d3plot`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_lsdyna_d3plot.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Group family members by base name; read the 64-word control block as 4- or 8-byte words in both endiannesses and choose the plausible NDIM, NUMNP and FILETYPE (1 for d3plot; values above 1000 flag 8-byte ids, verify against lasso-python). Treat the dotted suffix as a naming hint for renamed copies; validate the internal role independently.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Maintainer-run single-shell plate: assert node_count=4, shell_count=1 and state_count equals output intervals plus 1.

### Reuse and related fixtures

- [Ansys LS-DYNA keyword input deck](../ansys/lsdyna-keyword-deck.md): Preserve job, part and node identifiers for links to a verified source deck.

## Indexed result reader

Implement `ansys::fmt_lsdyna_d3plot::inspect` against the pinned snapshot. Decode control words (NUMNP, NEL8, NEL2, NEL4, NELT, NGLBV, IT, IU, IV, IA, NV3D, NV2D, MAXINT, IOSHL), geometry, user ids and part titles; iterate states until -999999.0 across family files. Optional oracle: lasso-python D3plot; optional disabled-by-default DPF LS-DYNA reader. SPH, airbag and adaptive sections need fixtures.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `title`, `lsdyna_release`, `word_size`, `node_count`, `solid_count`, `shell_count`, `beam_count`, `state_count`, `time_values`, `part_ids` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/lsdyna-d3plot/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Animate the deformed mesh by state, mapping displacement magnitude or von Mises to contours.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `ansys::fmt_lsdyna_d3plot::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Family missing d3plot02 between 01 and 03: stop after 01 and report the gap.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_lsdyna_d3plot.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
