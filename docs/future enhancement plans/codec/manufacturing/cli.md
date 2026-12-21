# Common Layer Interface

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `manufacturing/cli` · **Names to test:** `.cli`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/manufacturing/fmt_cli.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require CLI header start, geometry boundary and declared ASCII or binary profile.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A square contour and four hatch strokes show as separate layers of drawing data.

### Reuse and related fixtures

- [SLC slice contours](../manufacturing/slc.md): Share the layer profile and contour renderer while preserving dialect-specific winding.

## Layers and motion

Implement `manufacturing::fmt_cli::inspect` against the pinned snapshot. Parse units, layer coordinates, polyline direction and hatch segments. Validate binary widths and count fields separately.

Keep a record-indexed state sequence. Distinguish declared process intent from explicitly defined positions and preserve continuity breaks, units and coordinate frames. Do not assume a starting pose.

Return `encoding`, `scale`, `layers`, `polylines`, `hatches` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/manufacturing/cli/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle hatches over outlines and inspect layer elevation.

Provide a sequence cursor and synchronized source table. An unknown move or slice is a visible gap. Never expose a device-control action.

Implement `manufacturing::fmt_cli::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve machine-specific metadata, exact numbers and instruction order. A simplified path cannot reconstruct the source. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Unrelated CLI configuration text stays generic.
- **Boundary case:** Verify interrupted sequences do not join across missing data and switching display units leaves the original numeric records unchanged.
- **Integration:** add `tests/integration/formats/manufacturing/test_fmt_cli.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
