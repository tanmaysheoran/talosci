# LabVIEW project

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `systems/labview-project` · **Names to test:** `.lvproj`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/systems/fmt_labview_project.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm LabVIEW Project XML and typed Item hierarchy.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two targets referencing a common VI retain two edges.

### Reuse and related fixtures

- [LabVIEW virtual instrument](../systems/labview-vi.md): Use the document capability probe before offering a VI view.

## Snapshot dependency graph

Implement `systems::fmt_labview_project::inspect` against the pinned snapshot. Read targets, libraries, VI paths, build specifications and dependencies. Keep hardware and network destinations as redacted labels.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `targets`, `items`, `vi_refs`, `build_specs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/systems/labview-project/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Expand targets and inspect shared VI dependencies.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `systems::fmt_labview_project::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Unreachable target information never initiates discovery.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/systems/test_fmt_labview_project.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
