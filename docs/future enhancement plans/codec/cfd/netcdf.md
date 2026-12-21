# NetCDF dataset

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/netcdf` · **Names to test:** `.nc`, `.nc4`, `.cdf`, `.h5`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_netcdf.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Detect classic CDF signatures or a NetCDF-4 data model through a bounded library probe. Exclude numeric control programs.
2. **Disambiguate.** Include competing fixtures from [Text CNC and additive G-code](../manufacturing/gcode.md), [CFD General Notation System](../cfd/cgns.md), [Exodus II](../cfd/exodus.md), [HDF5 container](../cfd/hdf5.md). Keep ties ambiguous.
3. **Write the positive test first.** Raw 3 with scale 2 and offset 1 gives 7; fill data remain masked.

### Reuse and related fixtures

- [HDF5 container](../cfd/hdf5.md): For HDF-backed variants share dataset limits and selection reads. Keep application-specific hierarchy validation here.

## Scientific arrays

Implement `cfd::fmt_netcdf::inspect` against the pinned snapshot. List dimensions, coordinate variables, units and fill/scaling attributes. Read a selected hyperslab, mask missing values before unpacking scale and offset.

Identify the actual container and specialized schema before selecting a reader. Enumerate shape, storage order, dtype and attributes before loading a slice. Disable external links, automatic filters and recursive reference expansion.

Return `variant`, `dimensions`, `variables`, `attributes`, `unlimited_axes` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/netcdf/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Choose a variable and slice along named axes with explicit units.

Let users select dimensions and inspect an original value. Label subsampling and missing values. Without a supported array reader show verified descriptors only.

Implement `cfd::fmt_netcdf::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original chunking, indexes, user blocks and padding. Rewriting arrays through a scientific library is unsuitable for byte reconstruction. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A G-code .nc is routed to manufacturing.
- **Boundary case:** Test a tiny slice of a large declared shape, an unsupported datatype and a missing reference. Assert bounded allocation and explicit missing-data indicators.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_netcdf.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
