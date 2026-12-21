# Packaged IFC

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/ifczip` · **Names to test:** `.ifczip`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_ifczip.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require an archive with an unambiguous IFC model and validated IFC schema.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A zipped copy of a two-storey IFC preserves the same product IDs.

### Reuse and related fixtures

- [Industry Foundation Classes](../cad/ifc.md): Reuse the scoped product and placement map; retain the originating application’s IDs alongside IFC IDs.

## Package directory and members

Implement `cad::fmt_ifczip::inspect` against the pinned snapshot. Index archive members before passing the chosen model to the IFC adapter. Track referenced resources with member-scoped IDs.

Build a validated directory and relationship graph before opening payloads. For archive variants, compare declared and expanded sizes, reject colliding names and check each member against the remaining cumulative budget. Retain unsupported parts as entries.

Return `model_member`, `schema`, `storeys`, `resources` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/ifczip/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch storeys and inspect which packaged model contributed a selected product.

Expose the selected member and its parent document. If a representation is absent, provide the verified member tree and report the exact missing role.

Implement `cad::fmt_ifczip::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact container bytes. Consider the shared ZIP experiment only for verified ZIP inputs after a separate corpus benchmark. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Multiple candidate models require explicit selection.
- **Boundary case:** Add an oversized member and a duplicate normalized path to the archive tests. Both must stop expansion before materialization.
- **Integration:** add `tests/integration/formats/cad/test_fmt_ifczip.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
