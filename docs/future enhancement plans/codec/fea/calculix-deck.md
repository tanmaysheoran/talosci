# CalculiX input

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/calculix-deck` · **Names to test:** `.inp`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_calculix_deck.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Use CalculiX-specific features or job provenance; otherwise keep the Abaqus-compatible dialect shared.
2. **Disambiguate.** Include competing fixtures from [Mechanical APDL input command file](../ansys/mapdl-input-deck.md), [Abaqus input deck](../fea/abaqus-input.md), [AVS unstructured cell data](../cfd/avs-ucd.md). Keep ties ambiguous.
3. **Write the positive test first.** A single C3D4 step shows four exterior faces and a displacement request.

### Reuse and related fixtures

- [Abaqus input deck](../fea/abaqus-input.md): Share scoped entity labels and job references. Keyword commonality alone cannot identify a writer.

## Static record parser

Implement `fea::fmt_calculix_deck::inspect` against the pinned snapshot. Reuse keyword parsing, mapping `*NODE` FILE and `*EL` FILE requests, sets, material blocks and STEP order. Do not evaluate user subroutines.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `nodes`, `elements`, `sets`, `output_requests`, `steps` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/calculix-deck/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Pick a requested output and highlight its affected set.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `fea::fmt_calculix_deck::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Abaqus-only features trigger a dialect warning.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/fea/test_fmt_calculix_deck.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
