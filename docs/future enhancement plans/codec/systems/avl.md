# AVL geometry

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `systems/avl` · **Names to test:** `.avl`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/systems/fmt_avl.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check the title, Mach, symmetry, reference values and ordered surface/body keywords.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two stations and a YDUPLICATE instruction show one authored half and its reflection.

### Reuse and related fixtures

- [Airfoil coordinates](../systems/airfoil.md): Use an explicit profile link and retain the coordinate ordering when available.

## Static record parser

Implement `systems::fmt_avl::inspect` against the pinned snapshot. Parse literal SURFACE, SECTION, YDUPLICATE, CONTROL and AFILE entries. Apply scale and translation and distinguish authored sections from reflected geometry.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `reference_area`, `span`, `chord`, `surfaces`, `controls`, `airfoil_refs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/systems/avl/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a surface or control and inspect its section stations and chord lines.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `systems::fmt_avl::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A missing airfoil file leaves a chord outline with profile unknown.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/systems/test_fmt_avl.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
