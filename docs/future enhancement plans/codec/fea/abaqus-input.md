# Abaqus input deck

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/abaqus-input` · **Names to test:** `.inp`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_abaqus_input.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Recognize keyword blocks such as `*PART`, `*ASSEMBLY` and `*STEP`. A shared `*NODE` dialect may also be CalculiX.
2. **Disambiguate.** Include competing fixtures from [Mechanical APDL input command file](../ansys/mapdl-input-deck.md), [CalculiX input](../fea/calculix-deck.md), [AVS unstructured cell data](../cfd/avs-ucd.md). Keep ties ambiguous.
3. **Write the positive test first.** Two instances with local node 1 yield two qualified picks.

## Static record parser

Implement `fea::fmt_abaqus_input::inspect` against the pinned snapshot. Scan continuations, ** comments and `*INCLUDE` paths. Scope labels by instance, expand bounded NSET and ELSET ranges, join element connectivity and section assignments.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `parts`, `instances`, `nodes`, `elements`, `sets`, `steps` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/abaqus-input/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select an instance or set to highlight its elements and source keyword.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `fea::fmt_abaqus_input::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A CalculiX-compatible node-only deck stays a shared dialect without a vendor claim.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/fea/test_fmt_abaqus_input.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
