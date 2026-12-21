# Ansys Fluent legacy case file (text or binary sections)

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/fluent-case` · **Names to test:** `.cas`, `.cas.gz`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_fluent_case.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Check legacy Fluent section prefixes within budget. Decompress gzip only during deep inspection. Require case-specific settings plus validated dimension and zone records; distinguish a mesh-only stream. Decode binary sections only with verified section type and end markers.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Hand-authored 2D text case: 4 nodes, one quad cell, 4 wall faces, zone sections: assert cell_count=1 and zone_types includes wall.

### Reuse and related fixtures

- [Ansys Fluent or TGrid legacy mesh file](../ansys/fluent-mesh.md): Reuse the legacy section lexer and supported surface connectivity decoder.

## Static record parser

Implement `ansys::fmt_fluent_case::inspect` against the pinned snapshot. Lex sections with hexadecimal header fields; decode nodes (10, 2010, 3010), cells (12, 2012, 3012) with element types, faces (13, 2013, 3013) with bc and face types, periodic shadows (18) and zone names; store rp-variable Scheme text without evaluation. Cap allocations from declared counts. Reader dependency: gzip. Cell and face trees (58, 59).

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `fluent_release`, `dimension`, `precision`, `node_count`, `cell_count`, `face_count`, `zone_names`, `zone_types`, `model_settings` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/fluent-case/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Render boundary zones colored by zone type with per-zone toggles; interior faces hidden.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `ansys::fmt_fluent_case::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Binary section declaring 0xFFFFFFFF nodes: refuse allocation with limit_exceeded.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_fluent_case.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
