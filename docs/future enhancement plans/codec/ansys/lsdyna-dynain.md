# Ansys LS-DYNA dynain initial-state deck

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/lsdyna-dynain` · **Names to test:** `.dynain`, `dynain`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_lsdyna_dynain.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require keyword grammar written by `*INTERFACE_SPRINGBACK_LSDYNA` with `*INITIAL_STRESS_` or `*INITIAL_STRAIN_` cards; binary LSDA variants route to lsdyna-binout inventory (naming unverified). Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Hand-authored dynain with one shell and one `*INITIAL_STRESS_SHELL`: assert initial_stress_count=1.

### Reuse and related fixtures

- [Ansys LS-DYNA keyword input deck](../ansys/lsdyna-keyword-deck.md): Preserve job, part and node identifiers for links to a verified source deck.

## Static record parser

Implement `ansys::fmt_lsdyna_dynain::inspect` against the pinned snapshot. Reuse the keyword parser; read deformed `*NODE` coordinates, element and thickness cards, and count initial stress and strain records per element type, integration points and history variables. Cap record counts. History variable meaning depends on the material model.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `node_count`, `element_counts`, `initial_stress_count`, `initial_strain_count`, `history_variable_count`, `source_deck` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/lsdyna-dynain/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Render the deformed shell mesh colored by effective plastic strain from initial stress cards.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `ansys::fmt_lsdyna_dynain::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** INITIAL_STRESS card with fewer fields than declared integration points: reject the record with line number.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_lsdyna_dynain.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
