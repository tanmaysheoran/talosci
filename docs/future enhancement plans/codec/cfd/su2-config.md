# SU2 configuration

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cfd/su2-config` · **Names to test:** `.cfg`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cfd/fmt_su2_config.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a group of SU2 keys including solver or mesh format and mesh filename.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A config mapping inlet and wall resolves two groups.

### Reuse and related fixtures

- [SU2 mesh](../cfd/su2.md): Join boundary settings to a proven marker catalog.

## Static record parser

Implement `cfd::fmt_su2_config::inspect` against the pinned snapshot. Parse percent comments and multiline option tuples. Resolve mesh references and compare requested markers against the snapshot mesh.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `solver`, `mesh_filename`, `marker_groups`, `outputs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cfd/su2-config/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Choose a boundary condition to highlight its named markers.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `cfd::fmt_su2_config::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An ordinary INI-style .cfg file remains generic.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/cfd/test_fmt_su2_config.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
