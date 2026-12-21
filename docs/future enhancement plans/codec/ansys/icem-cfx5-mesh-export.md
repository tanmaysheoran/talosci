# Ansys ICEM CFD CFX-5 mesh export

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/icem-cfx5-mesh-export` · **Names to test:** `.cfx5`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_icem_cfx5_mesh_export.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match .cfx5 with a pinned signature from the ICEM CFX output interface (encoding unverified: text or binary). Pin by exporting two ICEM meshes and diffing leading bytes; distinguish from .cfx case files by extension and magic.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed ICEM export of the tetra cube: assert header_signature is pinned and linked_files includes the .uns.

### Reuse and related fixtures

- [Ansys ICEM CFD tetin geometry](../ansys/icem-tetin-geometry.md): Keep the source family names for matching verified geometry and solver regions.

## Geometry and topology

Implement `ansys::fmt_icem_cfx5_mesh_export::inspect` against the pinned snapshot. If the export proves to be text, count node and element records and region names after pinning the grammar. Optional licensed conversion via CFX tools only after proving they accept .cfx5, keeping results in the disposable preview cache. Link ICEM siblings. Opaque otherwise.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `header_signature`, `byte_size`, `producer`, `linked_files`, `derived_mesh_path`, `region_names` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/icem-cfx5-mesh-export/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a card with region names, or the derived grid view.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `ansys::fmt_icem_cfx5_mesh_export::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Text file renamed .cfx5 without the pinned signature: unclaimed.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_icem_cfx5_mesh_export.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
