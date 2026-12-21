# Ansys LS-DYNA keyword input deck

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/lsdyna-keyword-deck` · **Names to test:** `.k`, `.key`, `.dyn`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_lsdyna_keyword_deck.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require `*KEYWORD` or an unambiguous combination of LS-DYNA cards (`*NODE`, `*ELEMENT_`, `*PART`, `*MAT_`) after $ comments; reject PEM keys (-----BEGIN), Apple Keynote ZIP packages and Dynamo JSON graphs.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Hand-authored deck with 4 `*NODE`, one `*ELEMENT_SHELL` and `*PART` 1: assert node_count=4 and shell element count=1.

## Static record parser

Implement `ansys::fmt_lsdyna_keyword_deck::inspect` against the pinned snapshot. Parse cards by fixed width (8, 10 or 16 columns) or comma-delimited free format, honoring long-format flags (+ suffix, long=y; verify the percent suffix); read `*NODE`, `*ELEMENT_SHELL`, SOLID and BEAM, `*PART`, `*SECTION` and `*MAT` ids; list `*INCLUDE` paths within the snapshot only; leave `*PARAMETER` expressions unevaluated. Never run LS-DYNA.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `title`, `lsdyna_version_hint`, `node_count`, `element_counts`, `part_ids`, `material_types`, `include_files`, `parameter_count` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/lsdyna-keyword-deck/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Render shell and solid surfaces colored by part, with an include tree.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `ansys::fmt_lsdyna_keyword_deck::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** PEM private key named .key: classified sensitive, no content metadata or preview.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_lsdyna_keyword_deck.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
