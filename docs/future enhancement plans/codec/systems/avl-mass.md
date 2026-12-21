# AVL mass distribution

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `systems/avl-mass` · **Names to test:** `.mass`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/systems/fmt_avl_mass.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require consistent mass data rows with AVL units or context.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two 1 kg masses at X=0 and 2 m give center X=1 m.

### Reuse and related fixtures

- [AVL geometry](../systems/avl.md): Keep body axes and source length units consistent across geometry and mass data.

## Static record parser

Implement `systems::fmt_avl_mass::inspect` against the pinned snapshot. Parse Lunit, Munit, Tunit, gravity and density where present, then apply row scale and offset directives to signed inertias and mass locations.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `units`, `masses`, `centroids`, `inertia_terms`, `total_mass` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/systems/avl-mass/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a mass row to highlight its center and inspect the total.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `systems::fmt_avl_mass::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A zero net mass disables the combined center.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/systems/test_fmt_avl_mass.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
