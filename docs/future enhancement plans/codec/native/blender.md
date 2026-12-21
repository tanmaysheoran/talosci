# Blender project

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/blender` · **Names to test:** `.blend`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_blender.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate Blender header and version after a bounded supported wrapper decode.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two linked duplicates show two objects and one mesh datablock.

### Reuse and related fixtures

- [glTF JSON scene](../cad/gltf.md): Share accessor, transform and material validation for any glTF representation.

## Scene graph and geometry

Implement `native::fmt_blender::inspect` against the pinned snapshot. Use a version-aware static block/DNA reader for scene, mesh and object references. Exclude Python, drivers and library auto-load. Accept bound glTF for evaluated geometry.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `version`, `scenes`, `objects`, `meshes`, `libraries` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/blender/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a collection and inspect shared meshes and object transforms.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `native::fmt_blender::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original scene structure, references and numeric representations independently of the display mesh. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A Text datablock with a startup script is never run.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/native/test_fmt_blender.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
