# MATLAB MAT data

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `systems/matlab-mat` · **Names to test:** `.mat`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/systems/fmt_matlab_mat.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Distinguish legacy v4, level 5 and v7.3 HDF5 conventions. Confirm MATLAB variables before specialization.
2. **Disambiguate.** Include competing fixtures from [Polyflow material file](../ansys/polyflow-material.md), [Dymola trajectory](../systems/dymola.md). Keep ties ambiguous.
3. **Write the positive test first.** A 2 × 3 matrix with values 1–6 in column order gives row 2 column 1 equal to 2.

### Reuse and related fixtures

- [HDF5 container](../cfd/hdf5.md): For HDF-backed variants share dataset limits and selection reads. Keep application-specific hierarchy validation here.

## Scientific arrays

Implement `systems::fmt_matlab_mat::inspect` against the pinned snapshot. Use a bounded MAT reader for numeric arrays, with a separate HDF route for v7.3. Preserve column-major ordering, logicals, sparse arrays and real/imaginary parts. Never deserialize user objects.

Identify the actual container and specialized schema before selecting a reader. Enumerate shape, storage order, dtype and attributes before loading a slice. Disable external links, automatic filters and recursive reference expansion.

Return `variant`, `variables`, `classes`, `shapes`, `complex_flags` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/systems/matlab-mat/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a matrix slice or vector plot, preserving one-based labels in the source view.

Let users select dimensions and inspect an original value. Label subsampling and missing values. Without a supported array reader show verified descriptors only.

Implement `systems::fmt_matlab_mat::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original chunking, indexes, user blocks and padding. Rewriting arrays through a scientific library is unsuitable for byte reconstruction. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Unsupported objects are descriptive entries only.
- **Boundary case:** Test a tiny slice of a large declared shape, an unsupported datatype and a missing reference. Assert bounded allocation and explicit missing-data indicators.
- **Integration:** add `tests/integration/formats/systems/test_fmt_matlab_mat.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
