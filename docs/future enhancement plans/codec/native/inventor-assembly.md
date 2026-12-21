# Autodesk Inventor assembly

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/inventor-assembly` · **Names to test:** `.iam`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_inventor_assembly.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm Inventor assembly role and saved representation names.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A hinge in two positions rotates the child but retains its ID.

### Reuse and related fixtures

- [SOLIDWORKS assembly](../native/solidworks-assembly.md): Reuse occurrence-path, suppression and transform contracts across native product structures.
- [Autodesk Inventor part](../native/inventor-part.md): Share unit normalization and the supported Inventor document interface.

## Local document provider

Implement `native::fmt_inventor_assembly::inspect` against the pinned snapshot. Read occurrence paths and referenced files from a permitted Inventor reader. Apply design view visibility and positional representation transforms separately.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `design_views`, `positions`, `occurrences`, `part_refs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/inventor-assembly/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a design view then a position; inspect hidden occurrences.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_inventor_assembly::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A broken project library path stays unresolved.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_inventor_assembly.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
