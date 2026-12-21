# HyperView session

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/hyperview-session` · **Names to test:** `.mvw`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_hyperview_session.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm a HyperWorks session document with page and window structure.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two windows sharing one result expose two view definitions.

### Reuse and related fixtures

- [OptiStruct input deck](../fea/optistruct.md): For an OptiStruct run preserve design response IDs across the linked report and output.

## Snapshot dependency graph

Implement `fea::fmt_hyperview_session::inspect` against the pinned snapshot. Read static page/window declarations, model and results paths, and view settings. Never evaluate macros or source external scripts.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `pages`, `windows`, `model_refs`, `result_refs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/hyperview-session/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a page to inspect its window-to-dataset links.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `fea::fmt_hyperview_session::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Missing results keep the session graph intact.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/fea/test_fmt_hyperview_session.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
