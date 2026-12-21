# VTK polydata

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/vtp` · **Names to test:** `.vtp`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_vtp.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match VTKFile PolyData with typed Piece sections.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A four-index strip yields two consistently oriented triangles.

### Reuse and related fixtures

- [VTK unstructured grid](../cfd/vtu.md): Share versioned VTK XML header and array decoding. Validate the expected child and dataset type before dispatch.

## Geometry and topology

Implement `cfd::fmt_vtp::inspect` against the pinned snapshot. Decode Verts, Lines, Strips and Polys independently, preserving original cell ordering for field mapping. Convert triangle strips with alternating winding.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `points`, `vertices`, `lines`, `strips`, `polygons` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/vtp/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle point, line and polygon layers independently.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cfd::fmt_vtp::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An index beyond NumberOfPoints suppresses that primitive.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_vtp.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
