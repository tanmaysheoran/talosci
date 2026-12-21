# MATLAB Live Script

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `systems/matlab-live` · **Names to test:** `.mlx`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/systems/fmt_matlab_live.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate supported Live Editor XML package parts and relationships.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two code cells and one stored plot yield two cell anchors and one image.

### Reuse and related fixtures

- [MATLAB MAT data](../systems/matlab-mat.md): Share supported numeric array decoding with the relevant matrix conventions.

## Package directory and members

Implement `systems::fmt_matlab_live::inspect` against the pinned snapshot. Read code cells, narrative blocks and safe cached plot images. Skip active content, embedded widgets and system-dependent output.

Build a validated directory and relationship graph before opening payloads. For archive variants, compare declared and expanded sizes, reject colliding names and check each member against the remaining cumulative budget. Retain unsupported parts as entries.

Return `cells`, `headings`, `stored_outputs`, `images` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/systems/matlab-live/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Navigate cells and inspect the last saved plot with a stale-output indicator.

Expose the selected member and its parent document. If a representation is absent, provide the verified member tree and report the exact missing role.

Implement `systems::fmt_matlab_live::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact container bytes. Consider the shared ZIP experiment only for verified ZIP inputs after a separate corpus benchmark. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A linked web image is never requested.
- **Boundary case:** Add an oversized member and a duplicate normalized path to the archive tests. Both must stop expansion before materialization.
- **Integration:** add `tests/integration/formats/systems/test_fmt_matlab_live.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
