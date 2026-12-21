# Abaqus restart data

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/abaqus-restart` · **Names to test:** `.res`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_abaqus_restart.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Use job records identifying Abaqus restart output, excluding CFX result files.
2. **Disambiguate.** Include competing fixtures from [Ansys CFX results file](../ansys/cfx-results.md), [Ansys Polyflow results file](../ansys/polyflow-results.md), [Adams result channels](../fea/adams-results.md). Keep ties ambiguous.
3. **Write the positive test first.** Two restart increments in one step appear separately.

### Reuse and related fixtures

- [Abaqus input deck](../fea/abaqus-input.md): Share scoped entity labels and job references. Keyword commonality alone cannot identify a writer.

## Local document provider

Implement `fea::fmt_abaqus_restart::inspect` against the pinned snapshot. Read a permitted restart inventory keyed by job, step and increment. Report companion availability without invoking restart.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `job`, `steps`, `increments`, `required_files` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/abaqus-restart/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Browse restart points and highlight missing files.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `fea::fmt_abaqus_restart::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A CFX result with identical basename stays outside this reader.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/fea/test_fmt_abaqus_restart.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
