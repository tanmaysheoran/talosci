# VRML world

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/vrml` · **Names to test:** `.wrl`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_vrml.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check #VRML V1.0 ascii or V2.0 utf8; select a version-specific grammar.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A V2 quad terminated by -1 yields two display triangles.

### Reuse and related fixtures

- [X3D XML](../cad/x3d.md): Share static node and indexed-face processing after dialect-specific decoding.

## Scene graph and geometry

Implement `cad::fmt_vrml::inspect` against the pinned snapshot. Start with V2 Shape, Coordinate, Transform and IndexedFaceSet. Respect ccw and solid; keep V1 separator semantics isolated. Ignore behaviors and remote Inline targets.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `version`, `shapes`, `points`, `materials` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/vrml/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle wireframe and inspect winding per face set.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `cad::fmt_vrml::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original scene structure, references and numeric representations independently of the display mesh. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An absent coordinate reference suppresses that face set.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/cad/test_fmt_vrml.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
