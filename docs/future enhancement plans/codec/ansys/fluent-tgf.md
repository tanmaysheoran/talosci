# Ansys TGrid faceted geometry

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/fluent-tgf` · **Names to test:** `.tgf`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_fluent_tgf.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check the documented TGrid faceted geometry export against Fluent section grammar. Require node and surface sections, without assuming volume cells. Confirm with a Meshing export.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Export a cube surface with six zones. The six zones must be selectable even when the file contains no cells.

### Reuse and related fixtures

- [Ansys Fluent or TGrid legacy mesh file](../ansys/fluent-mesh.md): Reuse the legacy section lexer and supported surface connectivity decoder.

## Geometry and topology

Implement `ansys::fmt_fluent_tgf::inspect` against the pinned snapshot. Reuse the legacy Fluent node, face and boundary zone decoder. Preserve surface-only regions, detect open edges and omit cell connectivity when absent.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `producer`, `container_encoding`, `header_signature`, `node_count`, `face_count`, `zone_names` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/fluent-tgf/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle surface zones and highlight open edges. Show zone names for unsupported faces.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `ansys::fmt_fluent_tgf::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Random binary named .tgf: grammar probe fails, generic binary.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_fluent_tgf.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
