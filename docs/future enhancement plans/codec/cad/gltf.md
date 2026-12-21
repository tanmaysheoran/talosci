# glTF JSON scene

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/gltf` · **Names to test:** `.gltf`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_gltf.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Parse a JSON object with asset.version and valid glTF arrays. Start with 2.0.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two translated nodes sharing one indexed mesh show two instances and one mesh definition.

## Scene graph and geometry

Implement `cad::fmt_gltf::inspect` against the pinned snapshot. Traverse the default scene, compose matrix or TRS transforms, and validate bufferView offsets, accessor component type, stride and sparse indices. Restrict buffers to snapshot files or bounded data URIs.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `scenes`, `nodes`, `meshes`, `primitives`, `buffers`, `extensions_required` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/gltf/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a node instance, switch scenes and identify unresolved resources.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `cad::fmt_gltf::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original scene structure, references and numeric representations independently of the display mesh. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A bufferView crossing the buffer end blocks the primitive. Unsupported required extensions disable that view.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/cad/test_fmt_gltf.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
