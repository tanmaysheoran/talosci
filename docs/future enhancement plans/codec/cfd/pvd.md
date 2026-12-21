# ParaView data collection

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/pvd` · **Names to test:** `.pvd`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_pvd.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate VTKFile Collection with DataSet entries.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two parts at one time produce one time choice and two part controls.

### Reuse and related fixtures

- [VTK unstructured grid](../cfd/vtu.md): Share versioned VTK XML header and array decoding. Validate the expected child and dataset type before dispatch.

## Snapshot dependency graph

Implement `cfd::fmt_pvd::inspect` against the pinned snapshot. Group by timestep, group and part while retaining declared order. Resolve referenced VTK members using snapshot-relative paths.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `timesteps`, `groups`, `parts`, `files` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/pvd/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Scrub time and toggle parts independently.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `cfd::fmt_pvd::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing frame never reuses the previous mesh silently.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_pvd.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
