# Femap output candidate

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/femap-output` · **Names to test:** `.fno`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_femap_output.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Treat .fno attribution as unverified. Check the writing solver, including Autodesk Nastran, before assigning ownership. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A confirmed two-vector result exposes two named choices.

### Reuse and related fixtures

- [Femap neutral model](../fea/femap-neutral.md): Use a confirmed model export to establish label correspondence.

## Indexed result reader

Implement `fea::fmt_femap_output::inspect` against the pinned snapshot. Obtain release documentation, a native export and a matching neutral table. Use a confirmed reader to enumerate vectors and output sets; otherwise retain generic binary status.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `producer`, `release`, `output_sets`, `vectors` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/femap-output/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Choose a proven vector and inspect source labels.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `fea::fmt_femap_output::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A Femap directory alone never establishes FNO provenance.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/fea/test_fmt_femap_output.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
