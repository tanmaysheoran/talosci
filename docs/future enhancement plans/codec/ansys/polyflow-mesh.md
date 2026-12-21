# Ansys Polyflow mesh file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/polyflow-mesh` · **Names to test:** `.msh`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_polyflow_mesh.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Encoding unverified; accept only when Fluent grammar and Gmsh probes fail and pinned Polyflow signatures from a licensed save match. Corroborate with a project-associated Polyflow .dat or .res. Pin by saving two meshes of different size and diffing their headers.
2. **Disambiguate.** Include competing fixtures from [Ansys Fluent or TGrid legacy mesh file](../ansys/fluent-mesh.md), [Ansys ICEM CFD Fluent-format mesh export](../ansys/icem-fluent-mesh-export.md), [Gmsh MSH](../cfd/gmsh-mesh.md). Keep ties ambiguous.
3. **Write the positive test first.** Licensed Polyflow mesh: assert node_count equals Polydata statistics and owner_verified=true once pinned.

### Reuse and related fixtures

- [Ansys Polyflow data file](../ansys/polyflow-data.md): Bind the task and linked files to the same design point; corroborate file roles against the project records.

## Geometry and topology

Implement `ansys::fmt_polyflow_mesh::inspect` against the pinned snapshot. After pinning, read nodes, elements and region names within caps; otherwise report only a verified signature. The Fluent mesh parser applies only if Polyflow is proven to share that grammar.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `node_count`, `element_count`, `region_names`, `owner_verified` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/polyflow-mesh/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Render the surface grid colored by region.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `ansys::fmt_polyflow_mesh::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Fluent .msh: routed to fluent-mesh.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_polyflow_mesh.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
