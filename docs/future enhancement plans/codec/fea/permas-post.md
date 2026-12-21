# PERMAS postprocessing results

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/permas-post` · **Names to test:** `.post`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_permas_post.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a PERMAS export manifest and documented post version; suffix remains unverified alone. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two situations retain distinct displacement values.

### Reuse and related fixtures

- [PERMAS input](../fea/permas-deck.md): Link values to component-scoped source identifiers.

## Indexed result reader

Implement `fea::fmt_permas_post::inspect` against the pinned snapshot. Use an approved post interface or matching result export to identify situations, variants and fields. Keep result coordinate frames.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `situations`, `variants`, `fields`, `frames` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/permas-post/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch situation and inspect a field component.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `fea::fmt_permas_post::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unrelated postprocessor script remains inert.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/fea/test_fmt_permas_post.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
