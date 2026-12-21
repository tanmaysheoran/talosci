# Tecplot layout

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/tecplot-layout` · **Names to test:** `.lay`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_tecplot_layout.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require Tecplot layout markers or an approved layout inventory, excluding Creo layout.
2. **Disambiguate.** Include competing fixtures from [Creo layout](../native/creo-layout.md). Keep ties ambiguous.
3. **Write the positive test first.** Two frames referencing one dataset preserve both bindings.

### Reuse and related fixtures

- [Tecplot ASCII](../cfd/tecplot-ascii.md): Map compatible zone, variable and style keys to a common catalog.

## Snapshot dependency graph

Implement `cfd::fmt_tecplot_layout::inspect` against the pinned snapshot. Parse inert frame, dataset and variable bindings. Keep commands inactive and resolve relative file declarations only.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `frames`, `dataset_refs`, `variables`, `styles` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/tecplot-layout/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Switch frames and inspect their data dependencies.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `cfd::fmt_tecplot_layout::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing dataset leaves its layout frame visible.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_tecplot_layout.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
