# Ansys Meshing database inside a Workbench project

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/meshing-database` · **Names to test:** `.mshdb`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_meshing_database.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Expect Mesh-system databases under dp0/global/MECH (verify path per release); probe magic and container signatures on release-labelled samples.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed Fluid Flow project with a Fluent mesh export: assert exported_meshes contains one fluent-mesh-hdf5 or fluent-mesh path.

### Reuse and related fixtures

- [Ansys Workbench project and companion directory](../ansys/workbench-project.md): Reuse the design-point and system inventory. An archive uses a virtual root; standalone inputs may have no project.

## Local document provider

Implement `ansys::fmt_meshing_database::inspect` against the pinned snapshot. Link sibling exported meshes (Fluent .msh or .msh.h5, .cdb, .poly) within the owning system folder. Never launch Meshing. Sizing controls, inflation settings and named selections remain opaque; preview relies entirely on exported meshes.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `header_signature`, `byte_size`, `container_encoding`, `owning_system`, `exported_meshes` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/meshing-database/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a card plus the grid viewer for the first linked exported mesh.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_meshing_database::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** mshdb above the size cap: store chunked raw bytes and skip probes beyond the first 4 KiB.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_meshing_database.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
