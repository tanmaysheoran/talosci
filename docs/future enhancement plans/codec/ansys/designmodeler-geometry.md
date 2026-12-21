# Ansys DesignModeler geometry database

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/designmodeler-geometry` · **Names to test:** `.agdb`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_designmodeler_geometry.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match .agdb; record magic and container probe results. Expect dp0/SYS*/DM/*.agdb inside Workbench projects (verify path per release). Encoding stays unverified until release-labelled samples are sniffed and pinned. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed DesignModeler unit block saved with companion STEP: assert owning_system=DM and neutral_export_path resolves to the STEP file.

### Reuse and related fixtures

- [STEP Part 21](../cad/step.md): Reuse the optional tessellation and part-manifest contract for a validated neutral representation. Record the actual input type.
- [Ansys Workbench project and companion directory](../ansys/workbench-project.md): Reuse the design-point and system inventory. An archive uses a virtual root; standalone inputs may have no project.

## Local document provider

Implement `ansys::fmt_designmodeler_geometry::inspect` against the pinned snapshot. Record size, magic and owning system parsed from the project path. Never script DesignModeler, since journals are excluded. Link a user-committed neutral export (STEP, IGES or Parasolid x_t with verified source hash and configuration) as a source-bound preview input so the existing STEP/IGES preview renders it. Feature tree, parameters and body names stay opaque.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `header_signature`, `byte_size`, `container_encoding`, `owning_system`, `neutral_export_path` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/designmodeler-geometry/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a file card; when a neutral export is linked, open it in the CAD viewer with a derived-from-agdb badge.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_designmodeler_geometry::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Zero-byte .agdb: classify as empty, emit truncated warning, offer no preview and no derivation link.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_designmodeler_geometry.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
