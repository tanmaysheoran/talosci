# Ansys Fluent Common Fluid Format HDF5 case

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/fluent-case-hdf5` · **Names to test:** `.cas.h5`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_fluent_case_hdf5.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require the HDF5 superblock signature at offset 0 or a permitted user-block offset (512 × 2^n bytes); confirm /meshes and /settings groups (candidate CFF layout; pin per release with h5ls -r).
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed Fluent mixing-elbow tutorial saved as .cas.h5: assert zone_names equal the zone list recorded at save time.

### Reuse and related fixtures

- [HDF5 container](../cfd/hdf5.md): For HDF-backed variants share dataset limits and selection reads. Keep application-specific hierarchy validation here.
- [Ansys Fluent Common Fluid Format HDF5 mesh](../ansys/fluent-mesh-hdf5.md): Share the CFF mesh traversal for a pinned release; process settings separately.

## Scientific arrays

Implement `ansys::fmt_fluent_case_hdf5::inspect` against the pinned snapshot. Open read-only with dynamic plugin loading explicitly disabled and external links, external storage and virtual datasets refused. Read /meshes/1 zoneTopology datasets (ids, names, types, index ranges), node coords and face nodes, c0 and c1 within caps; keep settings text unevaluated. Reader dependency: HDF5 library. Optional disabled-by-default DPF Fluent reader.

Identify the actual container and specialized schema before selecting a reader. Enumerate shape, storage order, dtype and attributes before loading a slice. Disable external links, automatic filters and recursive reference expansion.

Return `fluent_release`, `dimension`, `mesh_count`, `node_count`, `cell_count`, `face_count`, `zone_names`, `zone_types`, `hdf5_filters` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/fluent-case-hdf5/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Render boundary zones as in fluent-case with zone toggles.

Let users select dimensions and inspect an original value. Label subsampling and missing values. Without a supported array reader show verified descriptors only.

Implement `ansys::fmt_fluent_case_hdf5::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original chunking, indexes, user blocks and padding. Rewriting arrays through a scientific library is unsuitable for byte reconstruction. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Dataset using an unregistered filter id: read refused with filter_unavailable and no plugin loads.
- **Boundary case:** Test a tiny slice of a large declared shape, an unsupported datatype and a missing reference. Assert bounded allocation and explicit missing-data indicators.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_fluent_case_hdf5.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
