# Ansys Electronics Desktop archive

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/aedt-project-archive` · **Names to test:** `.aedtz`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_aedt_project_archive.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Expect ZIP (verify on a licensed archive): require PK signature and one root .aedt, optionally with .aedtresults members and referenced external files. Otherwise classify as generic ZIP.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed archive of the HFSS fixture with results: assert member_formats includes aedt-project and includes_results=true.

### Reuse and related fixtures

- [Ansys Electronics Desktop project](../ansys/aedt-project.md): Reuse the nested block parser only after a release-specific grammar check.

## Package directory and members

Implement `ansys::fmt_aedt_project_archive::inspect` against the pinned snapshot. Apply workbench-project-archive caps and unsafe-path rejection; stream the .aedt to aedt-project in memory; inventory results members with sizes; record referenced external files (for example imported CAD or touchstone data) carried by the archive. Reader dependency: ZIP reader with deflate only. Encrypted members stay opaque.

Build a validated directory and relationship graph before opening payloads. For archive variants, compare declared and expanded sizes, reject colliding names and check each member against the remaining cumulative budget. Retain unsupported parts as entries.

Return `archive_entry_count`, `inflated_bytes`, `includes_results`, `member_formats`, `project_name`, `external_file_count` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/aedt-project-archive/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show the archive tree with sizes; the embedded project opens the aedt-project preview.

Expose the selected member and its parent document. If a representation is absent, provide the verified member tree and report the exact missing role.

Implement `ansys::fmt_aedt_project_archive::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact container bytes. Consider the shared ZIP experiment only for verified ZIP inputs after a separate corpus benchmark. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** aedtz nested inside aedtz beyond depth 1: recursion refused with nesting_limit warning.
- **Boundary case:** Add an oversized member and a duplicate normalized path to the archive tests. Both must stop expansion before materialization.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_aedt_project_archive.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
