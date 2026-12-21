# Adams graphics output

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/adams-graphics` · **Names to test:** `.gra`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_adams_graphics.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require Adams graphics provenance and a compatible export version.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A 90-degree rotation changes orientation while preserving position.

### Reuse and related fixtures

- [Adams solver model](../fea/adams-model.md): Retain part and marker IDs and source coordinate frames for the corresponding model.

## Indexed result reader

Implement `fea::fmt_adams_graphics::inspect` against the pinned snapshot. Read supported geometry poses and frame labels via an approved graphics export, resolving body IDs against the matching model.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `frames`, `body_ids`, `times`, `transforms` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/adams-graphics/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Scrub a selected body pose with the original coordinate axes.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `fea::fmt_adams_graphics::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing body ID disables that track.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/fea/test_fmt_adams_graphics.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
