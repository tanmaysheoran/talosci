# Workbench CFX-Mesh or Meshing database

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/cfx-mesh-database` · **Names to test:** `.cmdb`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_cfx_mesh_database.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Workbench documents .cmdb for both CFX-Mesh and Meshing. Determine the owner from a matching project cell. Confirm any container signature on a release-labeled fixture before decoding.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Owner-supplied legacy sample with provenance: assert header_signature is stable across re-ingest and owning_system is recorded from its path.

### Reuse and related fixtures

- [Ansys Workbench project and companion directory](../ansys/workbench-project.md): Reuse the design-point and system inventory. An archive uses a virtual root; standalone inputs may have no project.

## Local document provider

Implement `ansys::fmt_cfx_mesh_database::inspect` against the pinned snapshot. Record the validated header signature; link the same-system .agdb and any exported .gtm or Fluent .msh with an explicit project association. No vendor conversion is attempted; mesh controls and regions stay opaque unless a neutral export exists.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `header_signature`, `byte_size`, `container_encoding`, `owning_system`, `neutral_mesh_path` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/cfx-mesh-database/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a card; a linked neutral mesh opens in the grid viewer.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_cfx_mesh_database::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Text file renamed .cmdb: magic probe fails and it routes to generic text.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_cfx_mesh_database.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
