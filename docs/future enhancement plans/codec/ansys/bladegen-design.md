# Ansys BladeGen blade design file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/bladegen-design` · **Names to test:** `.bgd`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_bladegen_design.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Encoding unverified: pin with a licensed BladeGen save. Link same-folder TurboGrid inputs exported by BladeGen (.inf with hub, shroud and profile .curve files). Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed BladeGen export: assert span_count equals profile sections in the .curve file.

## Scene graph and geometry

Implement `ansys::fmt_bladegen_design::inspect` against the pinned snapshot. Parse linked .curve point lists (per-span x, y, z, with units declared in .inf; verify keys) for preview; parse .bgd itself only after grammar proof. Never launch BladeGen. Blade angle and thickness laws stay opaque.

Separate reusable definitions from occurrence paths. Compose parent-relative transforms once, preserve declared coordinate conventions and validate references before tessellation. Keep stable source IDs through instancing and sampling.

Return `bladegen_release`, `blade_count`, `linked_curve_files`, `span_count`, `units`, `owner_verified` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/bladegen-design/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Plot hub, shroud and profile curves in 3D or meridional view.

Use the tree and viewport together. Label any reduced representation and preserve unresolved nodes even when no tessellator is present.

Implement `ansys::fmt_bladegen_design::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve original scene structure, references and numeric representations independently of the display mesh. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Curve file with non-numeric rows: linked preview rejected, .bgd kept.
- **Boundary case:** Use an asymmetric translated fixture to check axis order and unit conversion. Switch quality without losing the selected source entity.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_bladegen_design.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
