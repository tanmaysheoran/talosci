# Mechanical APDL structural or coupled-field results

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mapdl-structural-results` · **Names to test:** `.rst`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mapdl_structural_results.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Distinguish binary Ansys results from reStructuredText and Polyflow restart data. Verify record framing, release, file identifier and the documented fdresu header. Join distributed parts only after matching job, partition map and result sets.
2. **Disambiguate.** Include competing fixtures from [Polyflow restart file](../ansys/polyflow-restart.md). Keep ties ambiguous.
3. **Write the positive test first.** Maintainer-solved SOLID185 cube under static load: assert node_count=8, result_set_count=1, dof_labels=[UX,UY,UZ].

## Indexed result reader

Implement `ansys::fmt_mapdl_structural_results::inspect` against the pinned snapshot. Decode results-header counts (nodes, elements, DOFs, sets, analysis type) and pointers to DSI, time, geometry and element-type records; read coordinates, connectivity and nodal DOF solutions per set. Optional oracle: ansys-mapdl-reader; optional disabled-by-default licensed DPF Server. Flag compressed records and 64-bit pointers.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `ansys_release`, `analysis_type`, `node_count`, `element_count`, `result_set_count`, `time_values`, `dof_labels`, `units_system`, `cyclic_sector_count` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mapdl-structural-results/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Animate the deformed shape with a set slider; map displacement magnitude to a contour with adjustable scale.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `ansys::fmt_mapdl_structural_results::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** File truncated inside the DSI record: truncated_record error, header metadata kept, no partial solution exposed.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mapdl_structural_results.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
