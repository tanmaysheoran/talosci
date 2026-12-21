# Legacy Mechanical simulation database

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mechanical-legacy` · **Names to test:** `.dsdb`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mechanical_legacy.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a legacy Mechanical project reference and a matching historical save release.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** One legacy analysis and one associated CDB yield one selectable analysis.

### Reuse and related fixtures

- [Ansys Workbench project and companion directory](../ansys/workbench-project.md): Reuse the design-point and system inventory. An archive uses a virtual root; standalone inputs may have no project.
- [Mechanical APDL CDWRITE coded database archive](../ansys/mapdl-cdb-archive.md): Reuse verified NBLOCK/EBLOCK interpretation for any confirmed coded database or embedded blocks.

## Local document provider

Implement `ansys::fmt_mechanical_legacy::inspect` against the pinned snapshot. Inspect documented container properties and inventory linked inputs; accept an explicitly authorized matching CDB export for mesh display without migrating the source.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `release`, `system`, `mesh_ref`, `analysis_types` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mechanical-legacy/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select an analysis and inspect its exported mesh link.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_mechanical_legacy::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A project that requires upgrade stays untouched.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mechanical_legacy.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
