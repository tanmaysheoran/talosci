# Dassault 3D XML

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/3dxml` · **Names to test:** `.3dxml`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_3dxml.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a 3D XML manifest and model root within the package.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two Instance3D nodes sharing one reference give two selectable placements.

## Package directory and members

Implement `cad::fmt_3dxml::inspect` against the pinned snapshot. Resolve Reference3D, Instance3D, RelativeMatrix and representation links using archive-relative identities. Use documented XML tessellation data or a licensed reader for opaque representations.

Build a validated directory and relationship graph before opening payloads. For archive variants, compare declared and expanded sizes, reject colliding names and check each member against the remaining cumulative budget. Retain unsupported parts as entries.

Return `references`, `instances`, `representations`, `missing_members` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/3dxml/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Expand the product tree, isolate an instance and inspect its transform.

Expose the selected member and its parent document. If a representation is absent, provide the verified member tree and report the exact missing role.

Implement `cad::fmt_3dxml::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact container bytes. Consider the shared ZIP experiment only for verified ZIP inputs after a separate corpus benchmark. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing representation retains the occurrence with an unresolved badge.
- **Boundary case:** Add an oversized member and a duplicate normalized path to the archive tests. Both must stop expansion before materialization.
- **Integration:** add `tests/integration/formats/cad/test_fmt_3dxml.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
