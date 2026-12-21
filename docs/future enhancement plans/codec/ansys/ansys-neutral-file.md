# ANSYS Neutral File geometry export

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/ansys-neutral-file` · **Names to test:** `.anf`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_ansys_neutral_file.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Accept text APDL-style command streams carrying a geometry-export producer comment (verify wording on DesignModeler or Workbench exports); reject files where APDL command tokens are a minority.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** ANF exported from a licensed unit block: assert volume_count=1 and keypoint_count=8 once command mapping is confirmed.

### Reuse and related fixtures

- [Mechanical APDL input command file](../ansys/mapdl-input-deck.md): Share inert APDL command and literal reference handling.

## Static record parser

Implement `ansys::fmt_ansys_neutral_file::inspect` against the pinned snapshot. Tokenize and histogram commands; map keypoint, line, area and volume definitions to topology counts only after confirming command names on a release-labelled export; keep unknown commands verbatim. Never /INPUT into MAPDL. NURBS surface data may need an unverified decoder.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `producer`, `command_histogram`, `keypoint_count`, `line_count`, `area_count`, `volume_count`, `units_hint` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/ansys-neutral-file/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Plot literal keypoints and straight edges in 3D; fall back to a text outline grouped by entity type.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `ansys::fmt_ansys_neutral_file::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Single 2 GB line: line-length cap aborts with limit_exceeded and the raw bytes remain stored.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_ansys_neutral_file.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
