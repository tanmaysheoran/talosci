# Ansys Mechanical standalone database

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mechanical-standalone-database` · **Names to test:** `.mechdat`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mechanical_standalone_database.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match .mechdat saved by Mechanical outside Workbench; probe magic and container signatures; locate the companion solver folder (naming such as NAME_Mech_Files is unverified; confirm on a licensed save). Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed standalone save of the solved cube model: assert companion_folder resolves and linked_solver_files includes ds.dat.

### Reuse and related fixtures

- [Ansys Mechanical database inside a Workbench project](../ansys/mechanical-database.md): Share the solver-file role mapping without assuming a Workbench directory.

## Local document provider

Implement `ansys::fmt_mechanical_standalone_database::inspect` against the pinned snapshot. Inventory the companion folder without following symlinks and dispatch ds.dat, .rst and solve.out members to their plans. Never open Mechanical or run ACT. Model tree, named selections and boundary conditions stay opaque; only companion solver artifacts yield geometry.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `header_signature`, `byte_size`, `container_encoding`, `companion_folder`, `linked_solver_files` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mechanical-standalone-database/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a card with the companion file list; open linked mesh or result previews from it.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_mechanical_standalone_database::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** mechdat whose companion folder is missing: classify, companion_folder empty, missing_companion warning.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mechanical_standalone_database.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
