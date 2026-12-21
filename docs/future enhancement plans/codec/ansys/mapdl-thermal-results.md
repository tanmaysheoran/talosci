# Mechanical APDL thermal results

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mapdl-thermal-results` · **Names to test:** `.rth`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mapdl_thermal_results.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Apply mapdl-structural-results header checks and require TEMP among DOF labels; the .rth extension only corroborates.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Maintainer-solved SOLID70 bar with ends fixed at 0 and 100: assert dof_labels=[TEMP], temperature_min=0, temperature_max=100.

### Reuse and related fixtures

- [Mechanical APDL structural or coupled-field results](../ansys/mapdl-structural-results.md): Share validated MAPDL record framing only where confirmed. Check file-specific identifiers and pointer schemas before accessing data.

## Indexed result reader

Implement `ansys::fmt_mapdl_thermal_results::inspect` against the pinned snapshot. Reuse fdresu decoding; read nodal TEMP per set plus element heat flux and thermal gradient records when present; capture transient time points. Keep coupled-field TEMP stored in .rst under the structural plan. Optional oracles: ansys-mapdl-reader, disabled-by-default DPF. Surface-effect element records need fixture validation.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `ansys_release`, `analysis_type`, `node_count`, `element_count`, `result_set_count`, `time_values`, `dof_labels`, `temperature_min`, `temperature_max` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mapdl-thermal-results/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Map nodal TEMP to a temperature contour with time slider and probe readouts.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `ansys::fmt_mapdl_thermal_results::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Structural .rst renamed .rth: DOF mismatch reclassifies it to mapdl-structural-results with an extension_mismatch warning.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mapdl_thermal_results.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
