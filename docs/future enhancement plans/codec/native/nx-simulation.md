# Simcenter simulation

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/nx-simulation` · **Names to test:** `.sim`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_nx_simulation.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a Simcenter solution model linked to a FEM or an approved role report. Check competing STAR-CCM+ evidence.
2. **Disambiguate.** Include competing fixtures from [STAR-CCM+ simulation](../cfd/star-simulation.md). Keep ties ambiguous.
3. **Write the positive test first.** Two subcases share one FEM but select different constraints.

### Reuse and related fixtures

- [Simcenter finite element model](../native/nx-fem.md): Resolve the FEM identity before interpreting analysis selections or connections.

## Snapshot dependency graph

Implement `native::fmt_nx_simulation::inspect` against the pinned snapshot. Resolve solution, subcase, loads, constraints and FEM reference IDs. Join result fields only with matching mesh and subcase.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `solutions`, `subcases`, `loads`, `constraints`, `fem_refs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/nx-simulation/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Choose a subcase and highlight its associated groups on the referenced mesh.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `native::fmt_nx_simulation::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unrelated same-stem FEM is never selected by stem alone.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/native/test_fmt_nx_simulation.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
