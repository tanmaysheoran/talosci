# Binary glTF

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/glb` · **Names to test:** `.glb`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_glb.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check glTF magic, little-endian version 2, total length and aligned chunk boundaries.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** An interleaved stride-24 triangle returns three positions and three normals despite padding.

### Reuse and related fixtures

- [glTF JSON scene](../cad/gltf.md): Share accessor, transform and material validation for any glTF representation.

## Scene graph and geometry

Implement `cad::fmt_glb::inspect` against the pinned snapshot. Read the first JSON chunk and optional BIN, accounting for padding. Feed validated ranges into the glTF accessor reader; retain unknown chunks as descriptors. Keep interleaved attributes separate.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `version`, `chunks`, `meshes`, `primitives`, `binary_bytes` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/glb/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Inspect mesh primitives and toggle materials; report compressed resources a local decoder cannot handle.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `cad::fmt_glb::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc` first. Evaluate **P4-14** on eligible accessors with a complete residual map for interleaved attributes, JSON, padding and unknown chunks. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A second JSON chunk or an out-of-bounds accessor fails before rendering.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/cad/test_fmt_glb.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
