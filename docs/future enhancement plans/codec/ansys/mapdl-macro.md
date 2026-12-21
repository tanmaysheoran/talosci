# Mechanical APDL macro file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/mapdl-macro` · **Names to test:** `.mac`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_mapdl_macro.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Accept text whose lines tokenize as APDL commands with ARG1-AR19 references, `*GET`, `*IF` or `*DO`; reject binary content such as MacPaint images and non-APDL text.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Hand-written mymac.mac using ARG1, `*GET` and `*USE`,helper: assert argument_names=[ARG1] and called_macros=[helper].

### Reuse and related fixtures

- [Mechanical APDL input command file](../ansys/mapdl-input-deck.md): Share inert APDL command and literal reference handling.

## Static document records

Implement `ansys::fmt_mapdl_macro::inspect` against the pinned snapshot. Tokenize without evaluation; record argument usage, `*CREATE`, `*USE` and `*ULIB` targets, /INPUT, `*VWRITE` and /OUTPUT file targets; flag /SYS shell escapes and `*ABBR` as risk indicators. Never invoke, expand, substitute or simulate the macro.

Bound token and string lengths, decode with a verified encoding and retain source spans. Treat formulas and file-like values as data. Report unsupported grammar separately from malformed content.

Return `macro_name`, `argument_names`, `called_macros`, `file_outputs`, `system_calls_present`, `command_count` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/mapdl-macro/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show read-only highlighted source with a macro call graph and warning badges on /SYS lines.

Allow filtering and source selection. Display literal text with escaping and preserve the original download when decoding is incomplete.

Implement `ansys::fmt_mapdl_macro::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact encoding, comments, line endings and unknown records. Avoid serialization through normalized metadata. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Macro containing /SYS,echo test: nothing executes, system_calls_present=true, preview shows the warning badge.
- **Boundary case:** Check non-ASCII labels, clipped final records and an active-looking value. No command, expression or URI may execute.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_mapdl_macro.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
