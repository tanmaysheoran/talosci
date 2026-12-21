# Gmsh MSH

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/gmsh-mesh` · **Names to test:** `.msh`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_gmsh_mesh.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Reuse the $MeshFormat probe; require documented version and mode before further parsing.
2. **Disambiguate.** Include competing fixtures from [Ansys Fluent or TGrid legacy mesh file](../ansys/fluent-mesh.md), [Ansys ICEM CFD Fluent-format mesh export](../ansys/icem-fluent-mesh-export.md), [Ansys Polyflow mesh file](../ansys/polyflow-mesh.md). Keep ties ambiguous.
3. **Write the positive test first.** Equivalent 2.2 and 4.1 triangles with nonconsecutive tags yield one face.

## Geometry and topology

Implement `cfd::fmt_gmsh_mesh::inspect` against the pinned snapshot. Handle 2.2 lists and 4.1 entity blocks separately. Map sparse node tags, element types and physical names. Validate endian marker in binary mode.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `version`, `encoding`, `entities`, `nodes`, `element_types`, `physical_names` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/gmsh-mesh/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a physical group and inspect sparse source element tags.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cfd::fmt_gmsh_mesh::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A Fluent parenthesized mesh goes to the other candidate.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_gmsh_mesh.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
