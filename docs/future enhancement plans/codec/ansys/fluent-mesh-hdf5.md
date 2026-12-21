# Ansys Fluent Common Fluid Format HDF5 mesh

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/fluent-mesh-hdf5` · **Names to test:** `.msh.h5`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_fluent_mesh_hdf5.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require the HDF5 signature and /meshes topology without solver settings or results groups (candidate schema; pin per release).
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed Fluent Meshing export of a unit cube: assert zone_names include the boundary names set at export.

### Reuse and related fixtures

- [HDF5 container](../cfd/hdf5.md): For HDF-backed variants share dataset limits and selection reads. Keep application-specific hierarchy validation here.

## Scientific arrays

Implement `ansys::fmt_fluent_mesh_hdf5::inspect` against the pinned snapshot. Implement the shared CFF mesh reader for a proven release with external links and dynamic plugins disabled. Load zone ranges and types, reconstruct face ownership from verified c0/c1 arrays and fetch referenced node coordinates in batches. Record overset and refinement-tree limitations explicitly.

Identify the actual container and specialized schema before selecting a reader. Enumerate shape, storage order, dtype and attributes before loading a slice. Disable external links, automatic filters and recursive reference expansion.

Return `producer`, `dimension`, `node_count`, `cell_count`, `face_count`, `zone_names`, `zone_types`, `cell_types` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/fluent-mesh-hdf5/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Render boundary zone surfaces with a cell-type histogram.

Let users select dimensions and inspect an original value. Label subsampling and missing values. Without a supported array reader show verified descriptors only.

Implement `ansys::fmt_fluent_mesh_hdf5::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original chunking, indexes, user blocks and padding. Rewriting arrays through a scientific library is unsuitable for byte reconstruction. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** HDF5 external link to an outside file: link refused and warning emitted.
- **Boundary case:** Test a tiny slice of a large declared shape, an unsupported datatype and a missing reference. Assert bounded allocation and explicit missing-data indicators.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_fluent_mesh_hdf5.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
