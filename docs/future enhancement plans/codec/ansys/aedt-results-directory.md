# Ansys Electronics Desktop results directory

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/aedt-results-directory` · **Names to test:** `*.aedtresults/`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_aedt_results_directory.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match a directory named NAME.aedtresults beside NAME.aedt; member layout is unverified per release, so pin it from a licensed solved fixture. Skip lock and temporary files. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed solved HFSS fixture: assert design_folder_count=1 and total_bytes equals summed member sizes.

### Reuse and related fixtures

- [Ansys Electronics Desktop project](../ansys/aedt-project.md): Reuse the nested block parser only after a release-specific grammar check.

## Snapshot dependency graph

Implement `ansys::fmt_aedt_results_directory::inspect` against the pinned snapshot. Walk without following symlinks and with depth and file-count caps; inventory per-design subfolders, sizes and extensions; parse text members only when they use $begin grammar. Binary field and mesh data stay opaque; neither DPF nor pyaedt is used. Solution validity cannot be checked statically.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `project_name`, `design_folder_count`, `total_bytes`, `member_extensions`, `text_member_count` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/aedt-results-directory/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a size treemap by design folder.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `ansys::fmt_aedt_results_directory::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Results directory without a sibling .aedt: orphan_results warning.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_aedt_results_directory.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
