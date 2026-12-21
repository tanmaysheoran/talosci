# Mechanical APDL assembled full matrices

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mapdl-full-matrices` · **Names to test:** `.full`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mapdl_full_matrices.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require the standard header plus the full-file header (fdfull); pin the file unit on a fixture. Expect it after modal, harmonic or matrix-export solves, including WRFULL runs.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** SOLID185 cube modal full file: assert equation_count and nonzero_count equal ansys-mapdl-reader values.

### Reuse and related fixtures

- [Mechanical APDL structural or coupled-field results](../ansys/mapdl-structural-results.md): Share validated MAPDL record framing only where confirmed. Check file-specific identifiers and pointer schemas before accessing data.

## Indexed result reader

Implement `ansys::fmt_mapdl_full_matrices::inspect` against the pinned snapshot. Read the header (equations, nodes, symmetry and matrix flags), DOF reference and sparse stiffness and mass within byte caps. Optional oracle: ansys-mapdl-reader FullFile. Above caps, report header and sparsity summary only.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `ansys_release`, `equation_count`, `nonzero_count`, `has_mass`, `has_damping`, `symmetric` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mapdl-full-matrices/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Draw a zoomable sparsity plot of K with summary statistics.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `ansys::fmt_mapdl_full_matrices::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Header claiming 10^12 nonzeros: refuse allocation with limit_exceeded.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mapdl_full_matrices.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
