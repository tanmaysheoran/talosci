# KiCad project settings

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `adjacent/kicad-project` · **Names to test:** `.kicad_pro`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/adjacent/fmt_kicad_project.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require supported KiCad JSON metadata and project settings sections.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two net classes with different clearances show different values.

### Reuse and related fixtures

- [KiCad printed circuit board](../adjacent/kicad-board.md): Share project and entity names only with a confirmed board association.

## Snapshot dependency graph

Implement `adjacent::fmt_kicad_project::inspect` against the pinned snapshot. Read board design settings, net classes, text variables and declared sheet information. Treat same-stem board and schematic paths as suggestions until confirmed.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `version`, `net_classes`, `rules`, `sheets`, `related_files` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/adjacent/kicad-project/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a net class and inspect effective clearance and width settings.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `adjacent::fmt_kicad_project::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A malformed settings section leaves independent sections available.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/adjacent/test_fmt_kicad_project.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
