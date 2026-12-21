# Code_Aster command file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/aster-command` · **Names to test:** `.comm`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_aster_command.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Identify Code_Aster commands in Python syntax such as DEBUT and LIRE_MAILLAGE.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A mesh and one model assignment create a single dependency edge.

### Reuse and related fixtures

- [MED mesh and field exchange](../fea/med.md): Resolve any MED reference by the confirmed study association and named group IDs.

## Static record parser

Implement `fea::fmt_aster_command::inspect` against the pinned snapshot. Parse static calls, concept assignments, mesh logical units and result dependencies. Never evaluate Python or run a study.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `concepts`, `operators`, `logical_units` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/aster-command/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Trace a result concept back to its input mesh declaration.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `fea::fmt_aster_command::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Computed logical unit numbers remain unknown.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/fea/test_fmt_aster_command.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
