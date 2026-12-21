# HyperMesh ASCII

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/hypermesh-ascii` · **Names to test:** `.hmascii`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_hypermesh_ascii.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Recognize documented HyperMesh ASCII records and node/component structure.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Three nodes and one triangular shell resolve one face.

### Reuse and related fixtures

- [Nastran bulk data](../fea/nastran-bulk.md): Where present, cross-check the bulk model's grid map, property IDs and local axes.

## Static record parser

Implement `fea::fmt_hypermesh_ascii::inspect` against the pinned snapshot. Tokenize quoted parameters and parenthesized records without running command syntax. Build collector and node maps before connectivity.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `version`, `components`, `nodes`, `elements` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/hypermesh-ascii/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a component to highlight its nodes and source records.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `fea::fmt_hypermesh_ascii::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A malformed quoted component name stops the current record.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/fea/test_fmt_hypermesh_ascii.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
