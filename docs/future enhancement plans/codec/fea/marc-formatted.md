# Marc formatted post file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/marc-formatted` · **Names to test:** `.t19`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_marc_formatted.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm formatted Marc post output and release-specific sections.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Equivalent t16 and t19 outputs agree within printed precision.

### Reuse and related fixtures

- [Marc binary post file](../fea/marc-binary.md): Use a common entity and increment catalog after checking encoding-specific records.

## Indexed result reader

Implement `fea::fmt_marc_formatted::inspect` against the pinned snapshot. Stream model and increment blocks using the documented formatted post schema; retain component, layer and integration position.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `increments`, `blocks`, `layers`, `components` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/marc-formatted/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Choose an increment to inspect an element history.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `fea::fmt_marc_formatted::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A clipped final block is labeled incomplete.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/fea/test_fmt_marc_formatted.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
