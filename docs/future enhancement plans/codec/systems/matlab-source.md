# MATLAB program

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `systems/matlab-source` · **Names to test:** `.m`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/systems/fmt_matlab_source.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require MATLAB syntax such as function or classdef with consistent end blocks; disambiguate Objective-C and Octave.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A function with two local helpers exposes three symbol entries.

## Static record parser

Implement `systems::fmt_matlab_source::inspect` against the pinned snapshot. Use a static grammar to gather signatures, sections, input arguments and literal data references. Preserve package and class namespaces.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `functions`, `classes`, `sections`, `data_refs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/systems/matlab-source/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Navigate sections and inspect function signatures and references.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `systems::fmt_matlab_source::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An eval or shell escape remains inert.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/systems/test_fmt_matlab_source.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
