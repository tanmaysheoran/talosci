# Simcenter assembly FEM

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/nx-assembly-fem` · **Names to test:** `.afm`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_nx_assembly_fem.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm assembly FEM type and component references via a Simcenter manifest.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two submeshes both containing node 1 expose two qualified IDs.

### Reuse and related fixtures

- [Simcenter finite element model](../native/nx-fem.md): Resolve the FEM identity before interpreting analysis selections or connections.

## Snapshot dependency graph

Implement `native::fmt_nx_assembly_fem::inspect` against the pinned snapshot. Build component transforms and connection groups. Namespace node labels by occurrence before displaying submeshes.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `components`, `connections`, `occurrences`, `mesh_refs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/nx-assembly-fem/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Isolate component meshes and inspect assembly connections.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `native::fmt_nx_assembly_fem::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing component leaves dependent connections unresolved.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/native/test_fmt_nx_assembly_fem.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
