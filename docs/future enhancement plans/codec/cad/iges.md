# IGES

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/iges` · **Names to test:** `.igs`, `.iges`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_iges.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Verify 80-column records with S, G, D, P and T section codes and sequence fields.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A 2 inch line on level 7 spans 50.8 mm after conversion.

### Reuse and related fixtures

- [STEP Part 21](../cad/step.md): Reuse the optional tessellation and part-manifest contract for a validated neutral representation. Record the actual input type.

## Scene graph and geometry

Implement `cad::fmt_iges::inspect` against the pinned snapshot. Join paired directory entries and parameter spans by pointer; respect global delimiters, Hollerith strings, unit flags and entity 124 transforms. Use optional IGESControl_Reader via the existing CAD worker for supported surfaces.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `entities`, `levels`, `unit_flag`, `curves`, `surfaces`, `bounds` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/iges/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter by level and switch between curves and tessellated surfaces; expose open shells.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `cad::fmt_iges::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original scene structure, references and numeric representations independently of the display mesh. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A parameter pointer past T leaves an unresolved entity and no inferred solid.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/cad/test_fmt_iges.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
