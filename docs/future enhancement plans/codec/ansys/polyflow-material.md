# Polyflow material file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/polyflow-material` · **Names to test:** `.mat`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_polyflow_material.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm the material role from a Polyflow project manifest before accepting .mat. Exclude MAT-file arrays.
2. **Disambiguate.** Include competing fixtures from [MATLAB MAT data](../systems/matlab-mat.md), [Dymola trajectory](../systems/dymola.md). Keep ties ambiguous.
3. **Write the positive test first.** Two materials retain separate parameter tables and declared units.

### Reuse and related fixtures

- [Ansys Polyflow data file](../ansys/polyflow-data.md): Bind the task and linked files to the same design point; corroborate file roles against the project records.

## Local document provider

Implement `ansys::fmt_polyflow_material::inspect` against the pinned snapshot. Read supported material model names, literal property tables and units from an authorized matched export. Treat constitutive functions as inert descriptions.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `material_names`, `models`, `properties`, `units` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/polyflow-material/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a material and inspect its viscosity table where saved.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_polyflow_material::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** MATLAB data renamed to the expected material filename remains unrelated.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_polyflow_material.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
