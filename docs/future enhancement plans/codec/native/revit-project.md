# Revit project

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/revit-project` · **Names to test:** `.rvt`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_revit_project.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm Revit project class and release using a permitted file info reader.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two levels with one wall each show one wall per filter.

### Reuse and related fixtures

- [Industry Foundation Classes](../cad/ifc.md): Reuse the scoped product and placement map; retain the originating application’s IDs alongside IFC IDs.

## Snapshot dependency graph

Implement `native::fmt_revit_project::inspect` against the pinned snapshot. Collect levels, element categories, phases and links from an approved static model export. Correlate stable source IDs with a bound IFC export when possible; avoid opening central models.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `release`, `levels`, `categories`, `phases`, `links` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/revit-project/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle levels and inspect selected elements by source ID.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `native::fmt_revit_project::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing linked project is represented without contacting a central server.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/native/test_fmt_revit_project.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
