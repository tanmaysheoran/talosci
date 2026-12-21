# PyFR mesh

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/pyfr-mesh` · **Names to test:** `.pyfrm`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_pyfr_mesh.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm a supported PyFR mesh schema and mesh identity using the matching release.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two partitions preserve shared connectivity identifiers.

### Reuse and related fixtures

- [HDF5 container](../cfd/hdf5.md): For HDF-backed variants share dataset limits and selection reads. Keep application-specific hierarchy validation here.

## Scientific arrays

Implement `cfd::fmt_pyfr_mesh::inspect` against the pinned snapshot. Use a pinned PyFR reader to enumerate element partitions, shape points, connectivity and boundary names. Retain order and mesh UUID for result matching.

Identify the actual container and specialized schema before selecting a reader. Enumerate shape, storage order, dtype and attributes before loading a slice. Disable external links, automatic filters and recursive reference expansion.

Return `mesh_uuid`, `partitions`, `element_types`, `shape_points`, `boundaries` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/pyfr-mesh/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Isolate a partition and inspect high-order sample points.

Let users select dimensions and inspect an original value. Label subsampling and missing values. Without a supported array reader show verified descriptors only.

Implement `cfd::fmt_pyfr_mesh::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original chunking, indexes, user blocks and padding. Rewriting arrays through a scientific library is unsuitable for byte reconstruction. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unknown schema falls back to HDF inspection.
- **Boundary case:** Test a tiny slice of a large declared shape, an unsupported datatype and a missing reference. Assert bounded allocation and explicit missing-data indicators.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_pyfr_mesh.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
