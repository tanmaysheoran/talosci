# Ansys ICEM CFD tetin geometry

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/icem-tetin-geometry` · **Names to test:** `.tin`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_icem_tetin_geometry.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Accept text containing tetin keywords such as define_family, prescribed_point, define_curve, define_surface and bspline blocks (verify the keyword set on release-labelled exports); reject terrain TIN and other text.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed ICEM single-box tetin: assert surface_count=6 and family_names matches the exporter list.

## Scene graph and geometry

Implement `ansys::fmt_icem_tetin_geometry::inspect` against the pinned snapshot. Tokenize records; count families, points, curves, surfaces and bodies; decode bspline orders, knots and control points for curves and surfaces within caps; ignore unknown keywords and trim loops initially. Never run ICEM Tcl or replay scripts.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `icem_release`, `family_names`, `point_count`, `curve_count`, `surface_count`, `body_count` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/icem-tetin-geometry/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Tessellate B-spline curves and surfaces colored by family, with family toggles.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `ansys::fmt_icem_tetin_geometry::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original scene structure, references and numeric representations independently of the display mesh. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Bspline declaring 10^9 control points: refuse allocation with limit_exceeded.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_icem_tetin_geometry.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
