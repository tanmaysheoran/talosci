# HDF5 container

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/hdf5` · **Names to test:** `.h5`, `.hdf5`, `.he5`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_hdf5.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Verify HDF5 signature at a legal superblock offset, including supported user blocks. Prefer a proven specialized schema.
2. **Disambiguate.** Include competing fixtures from [CFD General Notation System](../cfd/cgns.md), [Exodus II](../cfd/exodus.md), [NetCDF dataset](../cfd/netcdf.md). Keep ties ambiguous.
3. **Write the positive test first.** Two hard links to one array display two paths and one dataset identity.

## Scientific arrays

Implement `cfd::fmt_hdf5::inspect` against the pinned snapshot. Use a read-only HDF library with external filters and links disabled. Walk hard links by object identity and index group, datatype, shape, chunking and small attributes. Preserve HDF-EOS hints separately.

Identify the actual container and specialized schema before selecting a reader. Enumerate shape, storage order, dtype and attributes before loading a slice. Disable external links, automatic filters and recursive reference expansion.

Return `groups`, `datasets`, `dtypes`, `shapes`, `chunks`, `attributes` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/hdf5/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Browse the tree, select a numeric dataset and request one small slice.

Let users select dimensions and inspect an original value. Label subsampling and missing values. Without a supported array reader show verified descriptors only.

Implement `cfd::fmt_hdf5::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original chunking, indexes, user blocks and padding. Rewriting arrays through a scientific library is unsuitable for byte reconstruction. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An external link or unsupported filter leaves metadata available without opening anything.
- **Boundary case:** Test a tiny slice of a large declared shape, an unsupported datatype and a missing reference. Assert bounded allocation and explicit missing-data indicators.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_hdf5.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
