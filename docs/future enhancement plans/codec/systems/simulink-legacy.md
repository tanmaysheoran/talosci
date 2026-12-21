# Simulink MDL

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `systems/simulink-legacy` · **Names to test:** `.mdl`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/systems/fmt_simulink_legacy.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match Model or Library braces with Simulink System and Block records.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two subsystems each named Gain locally keep distinct paths.

### Reuse and related fixtures

- [Simulink SLX](../systems/simulink.md): Map block and signal identities into the shared diagram representation.

## Static record parser

Implement `systems::fmt_simulink_legacy::inspect` against the pinned snapshot. Tokenize nested objects, escaped strings and Line/Branch properties. Normalize into SLX-compatible graph IDs scoped by system path.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `model`, `systems`, `blocks`, `signals`, `callbacks` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/systems/simulink-legacy/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a subsystem and inspect signal connections and literal properties.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `systems::fmt_simulink_legacy::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A molecular model .mdl is excluded.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/systems/test_fmt_simulink_legacy.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
