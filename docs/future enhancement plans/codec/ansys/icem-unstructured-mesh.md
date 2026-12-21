# Ansys ICEM CFD unstructured domain file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/icem-unstructured-mesh` · **Names to test:** `.uns`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_icem_unstructured_mesh.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match .uns with a pinned binary signature from licensed ICEM saves (unverified); pair project-associated .fbc, .atr, .tin and .blk siblings. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Include competing fixtures from [FieldView unstructured dataset](../cfd/fieldview.md). Keep ties ambiguous.
3. **Write the positive test first.** Licensed tetra cube domain converted: assert derived mesh cell_count equals ICEM mesh info.

### Reuse and related fixtures

- [Ansys ICEM CFD tetin geometry](../ansys/icem-tetin-geometry.md): Keep the source family names for matching verified geometry and solver regions.

## Local document provider

Implement `ansys::fmt_icem_unstructured_mesh::inspect` against the pinned snapshot. Store bytes and group project siblings. Optional disabled-by-default licensed ICEM output interface converts to Fluent .msh with fixed arguments (invocation unverified; prove with its help output), feeding icem-fluent-mesh-export as a source-bound preview input. Never run Tcl scripts. Opaque without conversion.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `header_signature`, `byte_size`, `icem_release`, `linked_files`, `derived_mesh_path` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/icem-unstructured-mesh/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a card; render the derived mesh in the grid viewer.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_icem_unstructured_mesh::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Conversion timeout: process killed, partial outputs discarded, raw kept.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_icem_unstructured_mesh.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
