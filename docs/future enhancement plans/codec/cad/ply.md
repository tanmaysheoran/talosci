# Polygon File Format

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/ply` · **Names to test:** `.ply`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_ply.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require ply, format declaration and a bounded end_header line.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A big-endian file with shuffled coordinate properties and three points shows one triangle.

## Geometry and topology

Implement `cad::fmt_ply::inspect` against the pinned snapshot. Build ordered element/property descriptors, including list count types. Decode ASCII or declared binary endianness. Locate x/y/z and optional color by name. Validate every face list against vertex count.

Validate counts, index bases, orientation and finite coordinates before building buffers. Keep a source-to-display map through triangulation and sampling. Derive bounds from all validated positions and report incomplete scans explicitly.

Return `encoding`, `elements`, `properties`, `vertices`, `faces`, `bounds` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/ply/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch between colored points and faces when connectivity exists; inspect custom attributes.

Expose full and displayed counts separately. Picking a primitive must resolve to the original entity, even after decimation. Fall back to the geometry inventory when connectivity cannot be validated.

Implement `cad::fmt_ply::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc` first. Evaluate **P4-14** with verbatim header, property order, byte order, list widths and unknown properties. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A negative signed list count must stop before allocation.
- **Boundary case:** Test an empty geometry, an invalid coordinate and the minimum supported display budget. Verify finite bounds, valid indices, deterministic picks and no invented faces.
- **Integration:** add `tests/integration/formats/cad/test_fmt_ply.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
