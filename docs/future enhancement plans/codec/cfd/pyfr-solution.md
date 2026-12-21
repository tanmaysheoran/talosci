# PyFR solution

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/pyfr-solution` · **Names to test:** `.pyfrs`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_pyfr_solution.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require PyFR solution metadata and matching mesh UUID.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two solution times with one mesh UUID remain separate frames.

### Reuse and related fixtures

- [HDF5 container](../cfd/hdf5.md): For HDF-backed variants share dataset limits and selection reads. Keep application-specific hierarchy validation here.
- [PyFR mesh](../cfd/pyfr-mesh.md): Match the exact mesh UUID and supported release.

## Scientific arrays

Implement `cfd::fmt_pyfr_solution::inspect` against the pinned snapshot. Read saved configuration and statistics as text, then select one partition and component. Use the solver-specific variable convention and documented basis for interpolation.

Identify the actual container and specialized schema before selecting a reader. Enumerate shape, storage order, dtype and attributes before loading a slice. Disable external links, automatic filters and recursive reference expansion.

Return `mesh_uuid`, `time`, `solver`, `components`, `partitions` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/pyfr-solution/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a solution component and inspect the associated mesh samples.

Let users select dimensions and inspect an original value. Label subsampling and missing values. Without a supported array reader show verified descriptors only.

Implement `cfd::fmt_pyfr_solution::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original chunking, indexes, user blocks and padding. Rewriting arrays through a scientific library is unsuitable for byte reconstruction. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A mismatched UUID forbids a spatial overlay.
- **Boundary case:** Test a tiny slice of a large declared shape, an unsupported datatype and a missing reference. Assert bounded allocation and explicit missing-data indicators.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_pyfr_solution.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
