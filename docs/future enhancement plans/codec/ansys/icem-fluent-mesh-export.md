# Ansys ICEM CFD Fluent-format mesh export

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/icem-fluent-mesh-export` · **Names to test:** `.msh`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_icem_fluent_mesh_export.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate Fluent section grammar plus ICEM provenance in a section 0 producer record or an explicit export link to a confirmed ICEM project. A nearby .uns or .fbc alone is insufficient.
2. **Disambiguate.** Include competing fixtures from [Ansys Fluent or TGrid legacy mesh file](../ansys/fluent-mesh.md), [Ansys Polyflow mesh file](../ansys/polyflow-mesh.md), [Gmsh MSH](../cfd/gmsh-mesh.md). Keep ties ambiguous.
3. **Write the positive test first.** Licensed ICEM tetra cube exported to Fluent: assert producer=icem and zone_names equal family names.

### Reuse and related fixtures

- [Ansys Fluent or TGrid legacy mesh file](../ansys/fluent-mesh.md): Reuse the legacy section lexer and supported surface connectivity decoder.

## Geometry and topology

Implement `ansys::fmt_icem_fluent_mesh_export::inspect` against the pinned snapshot. Delegate parsing to fluent-mesh; add provenance fields and link .uns and .fbc families to zone names. Reader dependency: gzip. No ICEM execution. Use only unambiguous family names for zone joins.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `producer`, `icem_release`, `node_count`, `cell_count`, `zone_names`, `linked_files` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/icem-fluent-mesh-export/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Render the fluent-mesh boundary view labelled with ICEM family names.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `ansys::fmt_icem_fluent_mesh_export::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Fluent mesh without ICEM marks: delegated to fluent-mesh with producer unknown.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_icem_fluent_mesh_export.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
