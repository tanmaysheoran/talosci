# Additive Manufacturing File

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `manufacturing/amf` · **Names to test:** `.amf`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/manufacturing/fmt_amf.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate plain AMF XML or a ZIP with a confirmed AMF root.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two volumes with different materials show separate surfaces.

## Package directory and members

Implement `manufacturing::fmt_amf::inspect` against the pinned snapshot. Read object meshes, volumes, triangle indices, materials and constellation instances. Apply declared units and transformations; distinguish curved triangles from supported linear ones.

Build a validated directory and relationship graph before opening payloads. For archive variants, compare declared and expanded sizes, reject colliding names and check each member against the remaining cumulative budget. Retain unsupported parts as entries.

Return `units`, `objects`, `volumes`, `materials`, `constellations` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/manufacturing/amf/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle volumes and inspect material IDs and placement.

Expose the selected member and its parent document. If a representation is absent, provide the verified member tree and report the exact missing role.

Implement `manufacturing::fmt_amf::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact container bytes. Consider the shared ZIP experiment only for verified ZIP inputs after a separate corpus benchmark. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A cyclic constellation remains unresolved.
- **Boundary case:** Add an oversized member and a duplicate normalized path to the archive tests. Both must stop expansion before materialization.
- **Integration:** add `tests/integration/formats/manufacturing/test_fmt_amf.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
