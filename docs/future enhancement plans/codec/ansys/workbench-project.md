# Ansys Workbench project and companion directory

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/workbench-project` · **Names to test:** `.wbpj`, `*_files/`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_workbench_project.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Pair NAME.wbpj with sibling NAME_files/dp0/. Sniff leading bytes into container_encoding (xml, zip, gzip, opaque); parse XML only after release-labelled fixtures prove it, otherwise mark unverified. Skip _ProjectScratch folders and lock files. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Maintainer-saved one-system Static Structural project: assert companion_present=true, design_point_count=1, member_formats includes mechanical-database and mapdl-structural-results.

## Snapshot dependency graph

Implement `ansys::fmt_workbench_project::inspect` against the pinned snapshot. Walk NAME_files without following symlinks; inventory all numbered design-point system folders (for example SYS/MECH, SYS/DM, global/MECH) and dispatch members to sibling plans by validated content. Parse proven XML with DTDs and entity expansion disabled. Never launch RunWB2 or replay scripts; design-point parameters and links stay opaque without a verified schema.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `workbench_release`, `container_encoding`, `design_point_count`, `system_folders`, `member_formats`, `companion_present`, `total_bytes` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/workbench-project/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Expand a design point, select a system and open a member preview at the identical snapshot. Show missing companion and inaccessible child states in place.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `ansys::fmt_workbench_project::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Symlink outside the project plus a ../ entry inside _files: skip both, emit traversal warnings, never read outside the snapshot, still classify the project.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_workbench_project.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
