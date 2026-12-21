# Mechanical APDL FLOTRAN legacy CFD results

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mapdl-flotran-results` · **Names to test:** `.rfl`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mapdl_flotran_results.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Apply standard results-header checks; expect fluid DOFs (VX, VY, PRES, ENKE, ENDS). Mark legacy because FLOTRAN was retired from later MAPDL releases.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Owner-supplied FLUID141 channel results: assert dof_labels includes PRES and legacy_solver=flotran.

### Reuse and related fixtures

- [Mechanical APDL structural or coupled-field results](../ansys/mapdl-structural-results.md): Share validated MAPDL record framing only where confirmed. Check file-specific identifiers and pointer schemas before accessing data.

## Indexed result reader

Implement `ansys::fmt_mapdl_flotran_results::inspect` against the pinned snapshot. Reuse fdresu decoding for nodal velocity, pressure and turbulence quantities; source fixtures from archival owners with provenance because current releases cannot write them. DPF and ansys-mapdl-reader support unverified, so rely on the static path. FLUID141/142 element records stay undecoded.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `ansys_release`, `node_count`, `element_count`, `result_set_count`, `dof_labels`, `legacy_solver` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mapdl-flotran-results/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Draw velocity glyphs over a pressure contour with set selection.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `ansys::fmt_mapdl_flotran_results::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Header from an unrecognized older release: store raw with unsupported_release and no preview.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mapdl_flotran_results.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
