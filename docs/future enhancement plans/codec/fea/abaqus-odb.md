# Abaqus output database

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/abaqus-odb` · **Names to test:** `.odb`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_abaqus_odb.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require Abaqus ODB identification and a compatible local reader.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** One C3D8 block with eight integration points exposes all eight values without averaging.

### Reuse and related fixtures

- [Abaqus input deck](../fea/abaqus-input.md): Share scoped entity labels and job references. Keyword commonality alone cannot identify a writer.

## Indexed result reader

Implement `fea::fmt_abaqus_odb::inspect` against the pinned snapshot. Use a licensed odbAccess read-only session where permitted. Traverse rootAssembly.instances and steps, load one frame and fieldOutputs subset, preserve integration points, section points and component labels.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `instances`, `steps`, `frames`, `fields`, `positions`, `components` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/abaqus-odb/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch step, frame and component; select a labeled element to inspect integration-point values.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `fea::fmt_abaqus_odb::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An older database requiring upgrade is unavailable; never upgrade the tracked object.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/fea/test_fmt_abaqus_odb.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
