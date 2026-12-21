# Mechanical APDL reduced displacement file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mapdl-reduced-displacement` · **Names to test:** `.rdsp`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mapdl_reduced_displacement.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require the standard header and reduced-displacement layout (fdrdsp); pin the file unit number from a fixture before enforcing it.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Maintainer two-mode MSUP transient: assert mode_count=2 and time_point_count equals requested substeps.

### Reuse and related fixtures

- [Mechanical APDL structural or coupled-field results](../ansys/mapdl-structural-results.md): Share validated MAPDL record framing only where confirmed. Check file-specific identifiers and pointer schemas before accessing data.

## Indexed result reader

Implement `ansys::fmt_mapdl_reduced_displacement::inspect` against the pinned snapshot. Read counts (modes, time points, DOFs), the time vector and modal coordinates per step. Defer expansion to nodal displacements, which needs .mode or .rst. Confirm availability of the relevant records before using ansys-mapdl-reader for validation. Before plotting, check that the time vector is monotonic and that per-step arrays match the declared mode count.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `ansys_release`, `mode_count`, `time_point_count`, `time_values`, `dof_count` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mapdl-reduced-displacement/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Plot modal coordinates versus time as a line chart, one series per mode.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `ansys::fmt_mapdl_reduced_displacement::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Trailing length word mismatch in the third record: reject with truncated_record, keep header metadata, no chart.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mapdl_reduced_displacement.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
