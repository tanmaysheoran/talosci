# Exodus II

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/exodus` · **Names to test:** `.exo`, `.e`, `.ex2`, `.gen`, `.h5`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_exodus.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm Exodus dimensions and attributes through Exodus/NetCDF, excluding arbitrary NetCDF and MOOSE text.
2. **Disambiguate.** Include competing fixtures from [CFD General Notation System](../cfd/cgns.md), [NetCDF dataset](../cfd/netcdf.md), [HDF5 container](../cfd/hdf5.md). Keep ties ambiguous.
3. **Write the positive test first.** Two blocks with nonconsecutive element IDs preserve their maps.

### Reuse and related fixtures

- [HDF5 container](../cfd/hdf5.md): For HDF-backed variants share dataset limits and selection reads. Keep application-specific hierarchy validation here.
- [NetCDF dataset](../cfd/netcdf.md): Reuse the NetCDF dimension reader after confirming the model schema.

## Scientific arrays

Implement `cfd::fmt_exodus::inspect` against the pinned snapshot. Read coordinate arrays, element blocks, maps, side/node sets and time_whole. Decode element variables per block and preserve distribution factors.

Identify the actual container and specialized schema before selecting a reader. Enumerate shape, storage order, dtype and attributes before loading a slice. Disable external links, automatic filters and recursive reference expansion.

Return `dimensions`, `blocks`, `node_sets`, `side_sets`, `times`, `variables` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/exodus/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter by block and inspect a side set or selected transient variable.

Let users select dimensions and inspect an original value. Label subsampling and missing values. Without a supported array reader show verified descriptors only.

Implement `cfd::fmt_exodus::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original chunking, indexes, user blocks and padding. Rewriting arrays through a scientific library is unsuitable for byte reconstruction. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing result truth-table entry leaves the affected block uncolored.
- **Boundary case:** Test a tiny slice of a large declared shape, an unsupported datatype and a missing reference. Assert bounded allocation and explicit missing-data indicators.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_exodus.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
