# OpenFOAM dictionary

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/openfoam-dictionary` · **Names to test:** `controlDict`, `fvSchemes`, `fvSolution`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_openfoam_dictionary.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate FoamFile class dictionary or project-backed dictionary syntax.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two solvers under solvers expose two named children.

### Reuse and related fixtures

- [OpenFOAM case and marker](../cfd/openfoam-case.md): Use the same case root and regional time lookup. Permit a standalone file to return partial metadata.

## Static record parser

Implement `cfd::fmt_openfoam_dictionary::inspect` against the pinned snapshot. Tokenize comments, dimension sets, nested maps and literal includes. Map solver blocks, time controls and scheme names. Never execute directives, function objects or substitutions.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `object`, `blocks`, `includes`, `application`, `schemes` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/openfoam-dictionary/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter by keyword and follow resolved includes to their source entries.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `cfd::fmt_openfoam_dictionary::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A #codeStream value remains inert.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_openfoam_dictionary.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
