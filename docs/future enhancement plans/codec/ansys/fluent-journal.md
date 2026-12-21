# Ansys Fluent journal

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/fluent-journal` · **Names to test:** `.jou`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_fluent_journal.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Classify text as Fluent TUI (slash commands such as /file/read-case), Scheme (balanced parentheses) or Python-like; reject GAMBIT journals headed / Journal File for GAMBIT and binary content.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Hand-written journal reading cube.cas.h5, iterating 100 and writing data: assert iteration_requests=[100] and read_files=[cube.cas.h5].

### Reuse and related fixtures

- [Ansys Fluent legacy case file (text or binary sections)](../ansys/fluent-case.md): Link case roles only after verifying the source context and zone identifiers.

## Static document records

Implement `ansys::fmt_fluent_journal::inspect` against the pinned snapshot. Tokenize statically; record command histogram, read and write targets, iteration counts and solve commands; flag shell escapes such as leading !, (system ...) or os.system. Never replay, evaluate Scheme or run Python.

Bound token and string lengths, decode with a verified encoding and retain source spans. Treat formulas and file-like values as data. Report unsupported grammar separately from malformed content.

Return `journal_dialect`, `command_count`, `read_files`, `written_files`, `iteration_requests`, `shell_escape_present` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/fluent-journal/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a highlighted read-only journal with file references linked to their previews.

Allow filtering and source selection. Display literal text with escaping and preserve the original download when decoding is incomplete.

Implement `ansys::fmt_fluent_journal::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact encoding, comments, line endings and unknown records. Avoid serialization through normalized metadata. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Journal containing (system "echo test"): shell_escape_present=true and nothing executes.
- **Boundary case:** Check non-ASCII labels, clipped final records and an active-looking value. No command, expression or URI may execute.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_fluent_journal.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
