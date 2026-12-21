# Ansys Workbench project archive

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/workbench-project-archive` · **Names to test:** `.wbpz`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_workbench_project_archive.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require ZIP signature PK\x03\x04 and a readable central directory holding exactly one root .wbpj with matching NAME_files/ entries; otherwise classify as generic ZIP.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Archive the workbench-project fixture with results included: assert one .wbpj entry, includes_results=true, member_formats equal to the unarchived project's.

### Reuse and related fixtures

- [Ansys Workbench project and companion directory](../ansys/workbench-project.md): Reuse the design-point and system inventory. An archive uses a virtual root; standalone inputs may have no project.

## Package directory and members

Implement `ansys::fmt_workbench_project_archive::inspect` against the pinned snapshot. Index the central directory first; reject absolute, ../, drive-letter, backslash-escaped and duplicate names; cap entry count, total inflated bytes and per-entry compression ratio. Stream members in memory to sibling plans, never extracting into the workspace. Record whether results and user_files were archived. Reader dependency: ZIP reader with deflate only. Encrypted entries stay opaque.

Build a validated directory and relationship graph before opening payloads. For archive variants, compare declared and expanded sizes, reject colliding names and check each member against the remaining cumulative budget. Retain unsupported parts as entries.

Return `archive_entry_count`, `inflated_bytes`, `max_compression_ratio`, `project_name`, `includes_results`, `includes_user_files`, `member_formats`, `encrypted_entry_count` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/workbench-project-archive/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show the archive tree with sizes, reusing the workbench-project tree; members decode lazily when expanded.

Expose the selected member and its parent document. If a representation is absent, provide the verified member tree and report the exact missing role.

Implement `ansys::fmt_workbench_project_archive::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact container bytes. Consider the shared ZIP experiment only for verified ZIP inputs after a separate corpus benchmark. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Entry ../evil.wbpj plus a 10000:1 deflate member: reject with unsafe_path and limit_exceeded, store raw bytes only.
- **Boundary case:** Add an oversized member and a duplicate normalized path to the archive tests. Both must stop expansion before materialization.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_workbench_project_archive.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
