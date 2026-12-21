# Ansys Fluent Common Fluid Format HDF5 data

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/fluent-data-hdf5` · **Names to test:** `.dat.h5`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_fluent_data_hdf5.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Use the HDF5 superblock as a candidate signal. Corroborate the Fluent release, results hierarchy, phase metadata and role in the case inventory during bounded inspection. A group named /results alone is insufficient.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Mixing-elbow tutorial data after 10 iterations: assert iteration=10 and field_names includes SV_P.

### Reuse and related fixtures

- [HDF5 container](../cfd/hdf5.md): For HDF-backed variants share dataset limits and selection reads. Keep application-specific hierarchy validation here.
- [Ansys Fluent Common Fluid Format HDF5 case](../ansys/fluent-case-hdf5.md): Verify the paired mesh and zone catalog before exposing spatial selections.

## Scientific arrays

Implement `ansys::fmt_fluent_data_hdf5::inspect` against the pinned snapshot. Apply fluent-case-hdf5 hardening; enumerate /results/1 phase groups and cell and face field datasets per zone; read iteration and flow-time attributes after pinning their names on fixtures. Pair with .cas.h5 by an explicit case link and verified mesh identity, zone IDs, bounds and association counts. Reader dependency: HDF5 library. Optional disabled-by-default DPF cross-check.

Identify the actual container and specialized schema before selecting a reader. Enumerate shape, storage order, dtype and attributes before loading a slice. Disable external links, automatic filters and recursive reference expansion.

Return `fluent_release`, `iteration`, `flow_time`, `phase_count`, `field_names`, `zone_ids`, `paired_case`, `hdf5_filters` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/fluent-data-hdf5/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Map field datasets to a contour on paired case surfaces with phase and field pickers.

Let users select dimensions and inspect an original value. Label subsampling and missing values. Without a supported array reader show verified descriptors only.

Implement `ansys::fmt_fluent_data_hdf5::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original chunking, indexes, user blocks and padding. Rewriting arrays through a scientific library is unsuitable for byte reconstruction. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** dat.h5 paired with another mesh's case: zone id mismatch, contour refused.
- **Boundary case:** Test a tiny slice of a large declared shape, an unsupported datatype and a missing reference. Assert bounded allocation and explicit missing-data indicators.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_fluent_data_hdf5.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
