# XDMF mesh and array descriptor

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/xdmf` · **Names to test:** `.xdmf`, `.xmf`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_xdmf.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match Xdmf, Domain and Grid XML structure, including FEniCS exports.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A 3 × 3 coordinate dataset and one triangle yield one display face.

### Reuse and related fixtures

- [HDF5 container](../cfd/hdf5.md): For HDF-backed variants share dataset limits and selection reads. Keep application-specific hierarchy validation here.

## Snapshot dependency graph

Implement `cfd::fmt_xdmf::inspect` against the pinned snapshot. Validate Topology, Geometry and Attribute DataItems. Resolve XML or HDF dataset references and supported HyperSlab selections against dimensions and dtype.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `grids`, `times`, `topologies`, `attributes`, `data_refs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/xdmf/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a grid and inspect a cell or node attribute and its source dataset.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `cfd::fmt_xdmf::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing heavy-data file leaves the catalog browsable.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_xdmf.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
