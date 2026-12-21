# MOOSE input

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/moose` · **Names to test:** `.i`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_moose.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Recognize a consistent HIT block tree containing Mesh and other MOOSE sections.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two kernels bound to one variable produce two edges.

### Reuse and related fixtures

- [Exodus II](../cfd/exodus.md): Connect output data only when the run references the requested mesh.

## Static record parser

Implement `fea::fmt_moose::inspect` against the pinned snapshot. Parse hierarchical block names, literal types, variables, kernels and file references. Preserve substitutions without expansion; link verified Exodus outputs separately.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `blocks`, `mesh_type`, `variables`, `kernels`, `outputs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/moose/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a variable and inspect linked kernels.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `fea::fmt_moose::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A C preprocessor file with .i remains generic.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/fea/test_fmt_moose.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
