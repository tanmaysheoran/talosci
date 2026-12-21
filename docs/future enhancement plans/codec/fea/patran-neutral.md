# Patran neutral packets

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/patran-neutral` · **Names to test:** `.pat`, `.neu`, `.out`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_patran_neutral.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate packet type, ID and card count against Patran neutral documentation. Suffix alone is inconclusive.
2. **Disambiguate.** Include competing fixtures from [Creo neutral exchange](../native/creo-neutral.md), [Femap neutral model](../fea/femap-neutral.md), [GAMBIT neutral mesh](../cfd/gambit.md), [Ansys CFX-Solver output log](../ansys/cfx-solver-output.md), [OptiStruct solver report](../fea/optistruct-log.md), [Adams solver output](../fea/adams-log.md). Keep ties ambiguous.
3. **Write the positive test first.** A triangle with three node packets resolves all labels.

## Static record parser

Implement `fea::fmt_patran_neutral::inspect` against the pinned snapshot. Stream packet headers and consume declared card counts. Decode node and element packets, retain unknown packet summaries, validate end markers.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `packets`, `nodes`, `elements`, `groups` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/patran-neutral/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a group or packet to inspect its elements.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `fea::fmt_patran_neutral::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An invalid card count prevents desynchronizing subsequent packets.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/fea/test_fmt_patran_neutral.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
