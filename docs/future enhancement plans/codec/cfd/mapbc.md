# FUN3D boundary map

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/mapbc` · **Names to test:** `.mapbc`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_mapbc.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate boundary count and integer tag/code records with optional names.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two wall tags with one BC code stay separately selectable.

### Reuse and related fixtures

- [AFLR3 UGRID](../cfd/ugrid.md): Match original boundary tags before decimation.

## Static record parser

Implement `cfd::fmt_mapbc::inspect` against the pinned snapshot. Read declared entries and associate surface IDs only with a proven UGRID source. Retain raw codes when the solver profile is unknown.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `tags`, `codes`, `names`, `unmatched_tags` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/mapbc/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a boundary label and highlight matching surface faces.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `cfd::fmt_mapbc::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Duplicate tag definitions produce a conflict warning.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_mapbc.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
