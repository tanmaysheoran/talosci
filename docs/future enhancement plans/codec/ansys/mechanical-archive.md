# Ansys Mechanical standalone archive

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mechanical-archive` · **Names to test:** `.mechpz`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mechanical_archive.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Expect ZIP (unverified): require PK signature and exactly one root .mechdat; prove on a licensed Mechanical archive and pin member naming. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Archive of the standalone cube save: assert member_formats includes mechanical-standalone-database and includes_results matches the archive option.

### Reuse and related fixtures

- [Ansys Mechanical standalone database](../ansys/mechanical-standalone-database.md): Pass the selected principal member and companion directory to the standalone inventory.

## Package directory and members

Implement `ansys::fmt_mechanical_archive::inspect` against the pinned snapshot. Apply workbench-project-archive caps and unsafe-path rejection; stream the .mechdat and companion members to their plans in memory; record whether solver results were included. Reader dependency: ZIP reader with deflate only. Encrypted or unknown-compression entries stay opaque.

Build a validated directory and relationship graph before opening payloads. For archive variants, compare declared and expanded sizes, reject colliding names and check each member against the remaining cumulative budget. Retain unsupported parts as entries.

Return `archive_entry_count`, `inflated_bytes`, `includes_results`, `member_formats`, `mechdat_name` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mechanical-archive/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show the archive tree with sizes; members open their previews on demand.

Expose the selected member and its parent document. If a representation is absent, provide the verified member tree and report the exact missing role.

Implement `ansys::fmt_mechanical_archive::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact container bytes. Consider the shared ZIP experiment only for verified ZIP inputs after a separate corpus benchmark. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Archive with two root .mechdat entries: classify ambiguous_project and show the tree only.
- **Boundary case:** Add an oversized member and a duplicate normalized path to the archive tests. Both must stop expansion before materialization.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mechanical_archive.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
