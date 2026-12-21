# Ansys Workbench 11-era legacy project database

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/workbench-legacy-database` · **Names to test:** `.wbdb`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_workbench_legacy_database.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match .wbdb; record header_signature and probe CFB (D0CF11E0A1B11AE1), ZIP and XML signatures. Encoding is unverified: prove it with an owner-supplied legacy sample whose producer release is recorded, and pin the observed signature. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Owner-supplied provenance-recorded sample: assert header_signature equals the pinned value and companion_files lists its .dsdb sibling.

### Reuse and related fixtures

- [Ansys Workbench project and companion directory](../ansys/workbench-project.md): Reuse the design-point and system inventory. An archive uses a virtual root; standalone inputs may have no project.

## Snapshot dependency graph

Implement `ansys::fmt_workbench_legacy_database::inspect` against the pinned snapshot. Store exact bytes. Once the container is proven, list CFB stream names or ZIP member names read-only. Record sibling legacy files (.dsdb, .agdb, .dxdb, .eddb) by name in the same folder. Reader dependency: optional read-only CFB parser. No automated conversion; current Workbench migrates these only interactively, so contents stay opaque.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `container_encoding`, `header_signature`, `container_entries`, `companion_files`, `byte_size` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/workbench-legacy-database/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a file card with magic, container entries and detected legacy siblings as clickable links; no geometry view.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `ansys::fmt_workbench_legacy_database::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** SQLite database renamed .wbdb: the SQLite format 3 header routes it to generic handling and this plan never claims it.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_workbench_legacy_database.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
