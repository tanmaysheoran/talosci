# Ansys Mesh Morpher database

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mesh-morpher` · **Names to test:** `.rsx`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mesh_morpher.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** The Workbench file table assigns .rsx to Mesh Morpher. Require a matching system role and verify container framing on two saved revisions before decoding.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A project with one control and two linked grids has one control entry and two distinct grid roles.

### Reuse and related fixtures

- [Ansys Workbench project and companion directory](../ansys/workbench-project.md): Reuse the design-point and system inventory. An archive uses a virtual root; standalone inputs may have no project.

## Local document provider

Implement `ansys::fmt_mesh_morpher::inspect` against the pinned snapshot. Obtain a documented morph-control report and linked reference and deformed grids. Validate matching point IDs, frame and units. Extract only declared control labels until a supported reader confirms the database schema.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `release`, `system`, `control_labels`, `reference_grid`, `deformed_grid` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mesh-morpher/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a morph control and inspect the affected grid region when a verified mapping exists. Otherwise expose the system dependencies.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_mesh_morpher::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** .rsx outside any Ansys project: left unclaimed as generic binary.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mesh_morpher.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
