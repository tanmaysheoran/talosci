# VTK image data

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/vti` · **Names to test:** `.vti`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_vti.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require VTKFile ImageData with extents and spacing.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Extent 0 2 0 1 0 0 has six points.

### Reuse and related fixtures

- [VTK unstructured grid](../cfd/vtu.md): Share versioned VTK XML header and array decoding. Validate the expected child and dataset type before dispatch.

## Geometry and topology

Implement `cfd::fmt_vti::inspect` against the pinned snapshot. Derive inclusive dimensions per piece, map origin and direction matrix, and read only a chosen scalar slice when supported.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `extent`, `origin`, `spacing`, `direction`, `arrays` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/vti/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Move an orthogonal slice and inspect world coordinates.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cfd::fmt_vti::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original connectivity, ordering, precision and auxiliary records. Triangulation and display simplification are derived only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A zero spacing on an active dimension disables spatial measurement.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_vti.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
