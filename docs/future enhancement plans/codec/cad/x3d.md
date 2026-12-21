# X3D XML

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/x3d` · **Names to test:** `.x3d`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_x3d.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require the X3D root with profile/version and Scene.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** One DEF and one USE yield two instances.

## Scene graph and geometry

Implement `cad::fmt_x3d::inspect` against the pinned snapshot. Walk Transform, Shape and IndexedFaceSet nodes. Map DEF/USE references, split coordIndex at -1 and ignore Script and external fetch nodes.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `profile`, `version`, `shapes`, `definitions`, `instances` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/x3d/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select reused shapes and inspect transformed coordinates.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `cad::fmt_x3d::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original scene structure, references and numeric representations independently of the display mesh. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A recursive USE terminates with a warning.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/cad/test_fmt_x3d.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
