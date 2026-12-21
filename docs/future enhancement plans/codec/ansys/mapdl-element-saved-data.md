# Mechanical APDL element saved data

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mapdl-element-saved-data` · **Names to test:** `.esav`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mapdl_element_saved_data.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require the standard header on .esav and record the file unit. The record layout is not publicly documented (unverified). Expect verified same-run .rst and .osav siblings from nonlinear runs; multi-gigabyte sizes are normal. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Maintainer nonlinear run producing file.esav: assert jobname equals the sibling .rst jobname and file_unit is recorded.

### Reuse and related fixtures

- [Mechanical APDL structural or coupled-field results](../ansys/mapdl-structural-results.md): Share validated MAPDL record framing only where confirmed. Check file-specific identifiers and pointer schemas before accessing data.

## Local document provider

Implement `ansys::fmt_mapdl_element_saved_data::inspect` against the pinned snapshot. Store exact bytes and decode the standard header only; skip element state records. Record byte size per snapshot so reviewers can spot bloated restart data committed by accident. Never restart MAPDL from it; restart semantics stay solver-owned.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `ansys_release`, `jobname`, `file_unit`, `byte_size` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mapdl-element-saved-data/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a verified companion result to inspect the saved job and checkpoint context. Report only header facts for the state stream.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_mapdl_element_saved_data::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Header truncated at 40 words: classify corrupt, keep raw bytes, attempt no jobname link.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mapdl_element_saved_data.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
