# Radioss animation states

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/radioss-animation` · **Names to test:** `.anm`, `*A001`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_radioss_animation.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Prefer validated numbered A-state filenames and confirmed Radioss reader output. Verify .anm before enabling it.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** One element removed at state 2 reduces active count by one.

### Reuse and related fixtures

- [Radioss starter and engine decks](../fea/radioss.md): Validate part and element IDs against the relevant starter model.

## Indexed result reader

Implement `fea::fmt_radioss_animation::inspect` against the pinned snapshot. Index simulation time, deformation and element status per state; group by job and sequence. Treat H3D exports through their own reader.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `states`, `times`, `active_elements`, `variables` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/radioss-animation/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Scrub saved states and toggle deleted elements.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `fea::fmt_radioss_animation::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing state creates a visible time gap.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/fea/test_fmt_radioss_animation.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
