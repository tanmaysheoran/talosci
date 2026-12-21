# Ansys Polyflow mesh export from Ansys Meshing

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/polyflow-mesh-export` · **Names to test:** `.poly`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_polyflow_mesh_export.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Accept .poly written by the Ansys Meshing Polyflow export (verify on a licensed export); reject Triangle PSLG files whose first line holds vertex count, dimension, attributes and boundary markers.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed Meshing export of a 2D channel: assert element_count equals Meshing statistics.

### Reuse and related fixtures

- [Ansys Polyflow data file](../ansys/polyflow-data.md): Bind the task and linked files to the same design point; corroborate file roles against the project records.

## Geometry and topology

Implement `ansys::fmt_polyflow_mesh_export::inspect` against the pinned snapshot. Pin the grammar on a licensed export, then read node, element and named-region sections into connectivity within caps. Before pinning, store bytes with first-line signature. Element-type codes need a fixture-backed table.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `producer`, `node_count`, `element_count`, `region_names`, `dimension`, `owner_verified` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/polyflow-mesh-export/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Render the surface grid colored by region.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `ansys::fmt_polyflow_mesh_export::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Triangle .poly: unclaimed.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_polyflow_mesh_export.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
