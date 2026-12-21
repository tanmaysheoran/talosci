# Mechanical APDL modal matrices file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mapdl-modal-matrices` · **Names to test:** `.mode`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mapdl_modal_matrices.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require the standard header on .mode; pin file unit and record order from a fixture because public layout detail is limited (unverified). Expect a verified same-run .rst from the same modal solve. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Maintainer modal run: assert frequencies equal the sibling .rst values within 1e-9 relative.

### Reuse and related fixtures

- [Mechanical APDL structural or coupled-field results](../ansys/mapdl-structural-results.md): Share validated MAPDL record framing only where confirmed. Check file-specific identifiers and pointer schemas before accessing data.

## Indexed result reader

Implement `ansys::fmt_mapdl_modal_matrices::inspect` against the pinned snapshot. Read header counts and the eigenvalue or frequency vector; sample a bounded eigenvector slice for norm checks only; record storage flags. Refuse decoding beyond pinned records.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `ansys_release`, `mode_count`, `frequencies`, `dof_count`, `storage_flags` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mapdl-modal-matrices/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a frequency table with a bar chart of natural frequencies.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `ansys::fmt_mapdl_modal_matrices::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Non-Ansys file named model.mode: header check fails, classified generic binary.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mapdl_modal_matrices.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
