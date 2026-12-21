# Industry Foundation Classes

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/ifc` · **Names to test:** `.ifc`, `.p21`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_ifc.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Recognize an IFC FILE_SCHEMA in a Part 21 header, including IFC2X3 and IFC4 families.
2. **Disambiguate.** Include competing fixtures from [STEP Part 21](../cad/step.md), [STEP-NC machining exchange](../manufacturing/step-nc.md). Keep ties ambiguous.
3. **Write the positive test first.** Two walls on distinct storeys preserve separate GlobalIds and one visible wall per filter.

### Reuse and related fixtures

- [STEP Part 21](../cad/step.md): Share the Part 21 lexer and schema gate. Keep the application protocol and entity interpretation local.

## Scene graph and geometry

Implement `cad::fmt_ifc::inspect` against the pinned snapshot. Use optional IfcOpenShell. Index GlobalId, containment and aggregation edges, placement chains and project units. Tessellate supported products by storey without discarding property provenance.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `schema`, `project`, `sites`, `storeys`, `product_types`, `units` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/ifc/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter by storey and inspect a selected element’s property sets.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `cad::fmt_ifc::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original scene structure, references and numeric representations independently of the display mesh. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Cyclic IfcLocalPlacement leaves the element listed with unknown coordinates.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/cad/test_fmt_ifc.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
