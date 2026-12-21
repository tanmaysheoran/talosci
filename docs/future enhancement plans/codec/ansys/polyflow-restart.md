# Polyflow restart file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/polyflow-restart` · **Names to test:** `.rst`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_polyflow_restart.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require Polyflow restart provenance in the project cell and corroborating job information. Exclude MAPDL binary results and reStructuredText.
2. **Disambiguate.** Include competing fixtures from [Mechanical APDL structural or coupled-field results](../ansys/mapdl-structural-results.md). Keep ties ambiguous.
3. **Write the positive test first.** A run saved at 0.5 s exposes that time and one mesh link.

### Reuse and related fixtures

- [Ansys Polyflow data file](../ansys/polyflow-data.md): Bind the task and linked files to the same design point; corroborate file roles against the project records.

## Local document provider

Implement `ansys::fmt_polyflow_restart::inspect` against the pinned snapshot. Use a saved run report to index restart time, mesh reference and material configuration. Keep internal state opaque unless documented. Never restart a solve.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `system`, `job`, `time`, `mesh_ref`, `material_refs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/polyflow-restart/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Inspect the checkpoint and select its linked mesh.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_polyflow_restart::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An adjacent result from a different job remains unlinked.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_polyflow_restart.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
