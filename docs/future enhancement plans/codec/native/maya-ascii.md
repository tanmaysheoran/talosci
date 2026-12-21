# Maya ASCII

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/maya-ascii` · **Names to test:** `.ma`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_maya_ascii.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match Maya ASCII header and compatible createNode or setAttr statements.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two transform nodes and one mesh yield three named nodes.

## Static record parser

Implement `native::fmt_maya_ascii::inspect` against the pinned snapshot. Tokenize MEL statements without invoking MEL. Build supported DAG parent relations, literal transforms, mesh arrays and references. Ignore evaluation and plugins.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `version`, `nodes`, `connections`, `units`, `references` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/maya-ascii/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a DAG path and inspect static transform attributes.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `native::fmt_maya_ascii::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Embedded script nodes remain inert.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/native/test_fmt_maya_ascii.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
