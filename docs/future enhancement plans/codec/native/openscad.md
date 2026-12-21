# OpenSCAD source

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/openscad` · **Names to test:** `.scad`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_openscad.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require module or geometry syntax with balanced tokens.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A translated cube exposes its three explicit dimensions.

## Static record parser

Implement `native::fmt_openscad::inspect` against the pinned snapshot. Build a static syntax tree of modules, literal parameters, include/use and primitives. Display only a bounded literal transform subset or a bound mesh export. Never execute source.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `modules`, `parameters`, `includes`, `primitives` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/openscad/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select module definitions and inspect literal primitive placements.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `native::fmt_openscad::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A recursive module is listed once without evaluation.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/native/test_fmt_openscad.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
