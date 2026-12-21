# Structured grid connectivity

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/plot3d-connectivity` · **Names to test:** `.nmf`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_plot3d_connectivity.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a documented neutral map convention and referenced structured blocks.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A reversed matched pair highlights opposite parameter directions.

### Reuse and related fixtures

- [PLOT3D grid](../cfd/plot3d-grid.md): Bind block and dimension IDs to the selected grid.

## Static record parser

Implement `cfd::fmt_plot3d_connectivity::inspect` against the pinned snapshot. Parse face pairs, logical subranges and orientation permutations. Validate bounds against the companion grid.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `block_pairs`, `face_ranges`, `orientations` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/plot3d-connectivity/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Pick an interface to highlight both logical face ranges.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `cfd::fmt_plot3d_connectivity::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A face index outside the block is unresolved.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_plot3d_connectivity.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
