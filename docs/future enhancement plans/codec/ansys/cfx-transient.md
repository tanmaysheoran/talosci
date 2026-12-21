# Ansys CFX transient solution

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/cfx-transient` · **Names to test:** `.trn`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_cfx_transient.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Use CFX run metadata and a release-compatible reader to confirm transient binary output. Exclude text Fluent transcripts.
2. **Disambiguate.** Include competing fixtures from [Ansys Fluent transcript](../ansys/fluent-transcript.md). Keep ties ambiguous.
3. **Write the positive test first.** Steps 5 and 10 at 0.25 and 0.50 s appear at the recorded times.

### Reuse and related fixtures

- [Ansys CFX results file](../ansys/cfx-results.md): Share run identity, time and monitor naming rules.

## Indexed result reader

Implement `ansys::fmt_cfx_transient::inspect` against the pinned snapshot. Map saved timestep numbers to physical time through the parent result inventory. Use a licensed CFX export only for matching domains and fields; note variables omitted from partial transient saves.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `run`, `step`, `time`, `domains`, `fields` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/cfx-transient/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Choose a saved step and view a field on its associated grid.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `ansys::fmt_cfx_transient::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A transient file for a different mesh cannot inherit coordinates.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_cfx_transient.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
