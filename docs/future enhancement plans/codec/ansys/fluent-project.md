# Ansys Fluent standalone project file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/fluent-project` · **Names to test:** `.flprj`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_fluent_project.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Encoding and companion layout unverified. Prove by saving a licensed Fluent project and recording magic, text grammar and the companion directory (candidate name.cffdb, unverified). Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed project with one case and data pair: assert referenced_files lists both.

### Reuse and related fixtures

- [Ansys Fluent legacy case file (text or binary sections)](../ansys/fluent-case.md): Link case roles only after verifying the source context and zone identifiers.

## Snapshot dependency graph

Implement `ansys::fmt_fluent_project::inspect` against the pinned snapshot. If text, XML or JSON is proven, read referenced case, data and report paths with DTDs disabled; dispatch companion members by sniff without following symlinks. Reader dependency: hardened XML or JSON parser. Never launch Fluent. Report definitions stay opaque until pinned.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `container_encoding`, `header_signature`, `fluent_release`, `referenced_files`, `companion_folder` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/fluent-project/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a project tree linking case and data previews.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `ansys::fmt_fluent_project::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** flprj referencing an absolute host path: path recorded as external and never read.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_fluent_project.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
