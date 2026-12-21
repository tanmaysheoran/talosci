# Code_Aster text mesh

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/aster-mesh` · **Names to test:** `.mail`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_aster_mesh.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require ASTER mesh sections such as COOR_3D, FINSF and FIN.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A TRIA3 with three named nodes yields one face.

### Reuse and related fixtures

- [MED mesh and field exchange](../fea/med.md): Resolve any MED reference by the confirmed study association and named group IDs.

## Geometry and topology

Implement `fea::fmt_aster_mesh::inspect` against the pinned snapshot. Stream named nodes, typed element sections, GROUP_NO and GROUP_MA. Preserve string labels instead of assuming integer IDs.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `dimension`, `node_labels`, `element_types`, `groups` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/aster-mesh/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle named groups and inspect node membership.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `fea::fmt_aster_mesh::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Duplicate node names prevent an ambiguous join.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/fea/test_fmt_aster_mesh.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
