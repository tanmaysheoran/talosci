# Mechanical APDL element matrices file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mapdl-element-matrices` · **Names to test:** `.emat`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mapdl_element_matrices.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require the standard header plus the element-matrix header (fdemat); pin the file unit on a fixture. Expect verified same-run .rst or .full siblings from the same solve.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** SOLID185 cube emat: assert element_count=1 and a symmetric 24x24 stiffness matrix.

### Reuse and related fixtures

- [Mechanical APDL structural or coupled-field results](../ansys/mapdl-structural-results.md): Share validated MAPDL record framing only where confirmed. Check file-specific identifiers and pointer schemas before accessing data.

## Indexed result reader

Implement `ansys::fmt_mapdl_element_matrices::inspect` against the pinned snapshot. Read the element index table, per-element stiffness, mass, damping and load presence flags and DOF lists; decode one bounded matrix to verify symmetry. Optional oracle: ansys-mapdl-reader EmatFile. Large models read the index only.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `ansys_release`, `element_count`, `matrix_types`, `dof_per_node`, `symmetric_flags` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mapdl-element-matrices/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Render a heatmap of a selected element's stiffness matrix with DOF-labelled axes.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `ansys::fmt_mapdl_element_matrices::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Index pointer beyond end of file: reject with out_of_bounds_pointer.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mapdl_element_matrices.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
