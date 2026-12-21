# Ansys Electronics Desktop project

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/aedt-project` · **Names to test:** `.aedt`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_aedt_project.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require text beginning $begin 'AnsoftProject' with balanced $begin and $end blocks; treat .aedt.lock and .aedt.auto siblings as transient and exclude them.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed save of one HFSS design with Setup1: assert design_names=[HFSSDesign1] and setup_names includes Setup1.

## Snapshot dependency graph

Implement `ansys::fmt_aedt_project::inspect` against the pinned snapshot. Parse nested blocks into a depth-capped tree; read Desktop Version, Product and Created; enumerate designs from ProjectPreview DesignInfo (DesignName, Factory, IsSolved, setups; candidate block names, verify per release); decode the base64 thumbnail under image caps; flag IsEncrypted and encrypted components. Never run pyaedt or AEDT.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `aedt_release`, `product`, `design_names`, `design_types`, `setup_names`, `is_solved`, `thumbnail_present`, `encrypted` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/aedt-project/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show the thumbnail and a design list with solver types and setups.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `ansys::fmt_aedt_project::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Unbalanced $end at depth 0: parse error with line number, raw stored.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_aedt_project.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
