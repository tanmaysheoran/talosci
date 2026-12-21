# STEP Part 21

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/step` · **Names to test:** `.step`, `.stp`, `.p21`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_step.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require ISO-10303-21; and parse HEADER FILE_SCHEMA. Route IFC and AP238 schemas to their own readers.
2. **Disambiguate.** Include competing fixtures from [STEP-NC machining exchange](../manufacturing/step-nc.md), [Industry Foundation Classes](../cad/ifc.md). Keep ties ambiguous.
3. **Write the positive test first.** AP242 plate 20 × 10 × 2 mm placed twice 40 mm apart: two occurrences, one definition, overall X span 60 mm.

## Scene graph and geometry

Implement `cad::fmt_step::inspect` against the pinned snapshot. Tokenize DATA assignments before resolving references. Map PRODUCT_DEFINITION and NEXT_ASSEMBLY_USAGE_OCCURRENCE to instances. Extend cad_tools.tessellate_step_bytes via optional OpenCASCADE XDE for labels, locations and units. Preserve AP203/214/242 distinctions.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `schema`, `products`, `instances`, `solids`, `length_unit`, `bounds` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/step/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select an occurrence in the tree, fit its transformed faces and isolate it without hiding its twin.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `cad::fmt_step::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Preserve current raw storage and optional STEP tessellation. Evaluate **P4-12** on renumbered Part 21 entities, retaining original spellings, whitespace and ordering. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Put a quoted #42 and a missing real #42 in different records: retain the string, report the dangling edge.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/cad/test_fmt_step.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
