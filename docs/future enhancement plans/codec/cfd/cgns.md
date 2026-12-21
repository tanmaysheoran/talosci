# CFD General Notation System

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/cgns` · **Names to test:** `.cgns`, `.h5`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_cgns.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate CGNS node labels and base/zone hierarchy through CGNS library support for HDF5 or ADF.
2. **Disambiguate.** Include competing fixtures from [Exodus II](../cfd/exodus.md), [NetCDF dataset](../cfd/netcdf.md), [HDF5 container](../cfd/hdf5.md). Keep ties ambiguous.
3. **Write the positive test first.** One zone with vertex pressure and cell density exposes two distinct associations.

### Reuse and related fixtures

- [HDF5 container](../cfd/hdf5.md): For HDF-backed variants share dataset limits and selection reads. Keep application-specific hierarchy validation here.

## Scientific arrays

Implement `cfd::fmt_cgns::inspect` against the pinned snapshot. Read cell and physical dimensions, structured or unstructured Zone_t, coordinates, element sections, BC_t and GridLocation. Preserve base-scoped units and variable locations.

Identify the actual container and specialized schema before selecting a reader. Enumerate shape, storage order, dtype and attributes before loading a slice. Disable external links, automatic filters and recursive reference expansion.

Return `backend`, `bases`, `zones`, `dimensions`, `sections`, `solutions` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/cgns/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a zone and boundary family; inspect node versus cell values.

Let users select dimensions and inspect an original value. Label subsampling and missing values. Without a supported array reader show verified descriptors only.

Implement `cfd::fmt_cgns::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original chunking, indexes, user blocks and padding. Rewriting arrays through a scientific library is unsuitable for byte reconstruction. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An ordinary HDF5 group called Zone is insufficient.
- **Boundary case:** Test a tiny slice of a large declared shape, an unsupported datatype and a missing reference. Assert bounded allocation and explicit missing-data indicators.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_cgns.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
