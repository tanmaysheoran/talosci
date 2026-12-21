# Ansys Mechanical database inside a Workbench project

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mechanical-database` · **Names to test:** `.mechdb`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mechanical_database.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Expect dp0/global/MECH/*.mechdb inside a project (verify path per release); record magic and probe CFB and ZIP signatures. Encoding stays unverified until release-labelled samples are sniffed and pinned. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** workbench-project fixture mechdb: assert linked_solver_files includes ds.dat and file.rst and owning_system is recorded.

### Reuse and related fixtures

- [Ansys Workbench project and companion directory](../ansys/workbench-project.md): Reuse the design-point and system inventory. An archive uses a virtual root; standalone inputs may have no project.

## Local document provider

Implement `ansys::fmt_mechanical_database::inspect` against the pinned snapshot. Record owning system and release from the enclosing project; link solver-folder members (ds.dat, file.rst, solve.out) found through the workbench-project inventory. Never launch Mechanical or ACT extensions. Classify legacy .dsdb under its own future plan if encountered. Model tree, named selections and loads stay opaque.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `header_signature`, `byte_size`, `container_encoding`, `owning_system`, `linked_solver_files` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mechanical-database/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a card listing linked solver files; one click opens the ds.dat mesh or .rst result preview.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_mechanical_database::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** mechdb outside any _files tree: classify standalone, link nothing, emit orphan_database warning.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mechanical_database.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
