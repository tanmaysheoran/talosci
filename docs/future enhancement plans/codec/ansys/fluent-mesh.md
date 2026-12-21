# Ansys Fluent or TGrid legacy mesh file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/fluent-mesh` · **Names to test:** `.msh`, `.msh.gz`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_fluent_mesh.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require Fluent section grammar with node, cell and face sections, zone sections (45 or 39) and no data fields. Reject Gmsh ($MeshFormat) and Polyflow meshes; ICEM provenance hands off to icem-fluent-mesh-export.
2. **Disambiguate.** Include competing fixtures from [Ansys ICEM CFD Fluent-format mesh export](../ansys/icem-fluent-mesh-export.md), [Ansys Polyflow mesh file](../ansys/polyflow-mesh.md), [Gmsh MSH](../cfd/gmsh-mesh.md). Keep ties ambiguous.
3. **Write the positive test first.** Hand-authored single tetrahedron mesh with four wall faces: assert cell_types=[tetrahedral] and face_count=4.

## Geometry and topology

Implement `ansys::fmt_fluent_mesh::inspect` against the pinned snapshot. Implement a shared Fluent lexer for sections 10, 12, 13, 18, 39 and 45, delimiting unsupported trees 58/59; derive boundary surfaces from faces whose second cell index is zero. Cap declared counts and parenthesis nesting depth. Reader dependency: gzip. Triangulate verified convex faces as fans and require a validated polygon tessellator for others.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `producer`, `dimension`, `precision`, `node_count`, `cell_count`, `face_count`, `zone_names`, `zone_types`, `cell_types` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/fluent-mesh/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Render boundary zone surfaces with per-zone toggles and a cell-type histogram.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `ansys::fmt_fluent_mesh::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Gmsh 4.1 file named .msh: routed away and never parsed by this plan.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_fluent_mesh.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
