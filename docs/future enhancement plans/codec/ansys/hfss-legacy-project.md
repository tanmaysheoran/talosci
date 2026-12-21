# Ansoft HFSS legacy project

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/hfss-legacy-project` · **Names to test:** `.hfss`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_hfss_legacy_project.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Expect the same $begin 'AnsoftProject' grammar as .aedt (verify on an owner sample from a pre-AEDT HFSS release); pair a NAME.hfssresults directory if present and treat .lock siblings as transient.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Owner-supplied legacy HFSS sample: assert ansoft_version is recorded and design_names is non-empty.

### Reuse and related fixtures

- [Ansys Electronics Desktop project](../ansys/aedt-project.md): Reuse the nested block parser only after a release-specific grammar check.

## Snapshot dependency graph

Implement `ansys::fmt_hfss_legacy_project::inspect` against the pinned snapshot. Reuse the aedt-project block parser with the same depth and size caps; record legacy version, design list, setups and sweeps; inventory .hfssresults like aedt-results-directory. Never upgrade via AEDT. Preview blocks and thumbnails may be absent in older files.

Index roots and literal reference edges before parsing children. Resolve each against the pinned tree or validated package, recording the owner, expected role and missing state. Use occurrence identity for repeated definitions.

Return `ansoft_version`, `design_names`, `setup_names`, `results_folder_present` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/hfss-legacy-project/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show the design list with setups and the thumbnail when present.

Expose the dependency tree even when only some nodes have payloads. A selection should reveal its originating path and resolution state without changing the workspace.

Implement `ansys::fmt_hfss_legacy_project::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Track sources individually at their original paths. A derived graph must never become a required checkout dependency. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Binary .hfss failing the grammar: unclaimed with a grammar_mismatch warning.
- **Boundary case:** Modify only a referenced file in the next snapshot. The parent at the old revision must retain its old graph; a missing or lazy child cannot trigger automatic hydration.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_hfss_legacy_project.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
