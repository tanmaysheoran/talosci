# Wavefront OBJ

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/obj` · **Names to test:** `.obj`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_obj.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require compatible vertex and element records. Reject native compiled object bytes even with the same extension.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A planar quad using -4 through -1 yields one face and two display triangles.

## Geometry and topology

Implement `cad::fmt_obj::inspect` against the pinned snapshot. Tokenize continuation lines, v/vt/vn and f tuples. Resolve negative indices at record time; triangulate simple polygons with winding preserved. Join mtllib and usemtl by literal name within the snapshot.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `vertices`, `faces`, `groups`, `materials` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/obj/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle object groups and texture coordinates, select a triangle to inspect its source polygon.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cad::fmt_obj::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc` first. Evaluate **P4-14** with original vertex lexemes, negative indices, polygon boundaries, attribute tuples and original grouping. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Reject index zero; keep geometry with a warning when the material file is missing.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cad/test_fmt_obj.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
