# Patran session

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/patran-session` · **Names to test:** `.ses`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_patran_session.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require Patran command provenance and session text.
2. **Disambiguate.** Include competing fixtures from [Polydata session](../ansys/polyflow-session.md). Keep ties ambiguous.
3. **Write the positive test first.** Two database references appear in source order.

### Reuse and related fixtures

- [Patran neutral packets](../fea/patran-neutral.md): Reuse the exported mesh mapping, never assume a session is a model.

## Static document records

Implement `fea::fmt_patran_session::inspect` against the pinned snapshot. Tokenize session entries without executing PCL. Extract literal database opens, model group names and saved report paths.

Bound token and string lengths, decode with a verified encoding and retain source spans. Treat formulas and file-like values as data. Report unsupported grammar separately from malformed content.

Return `commands`, `groups`, `database_refs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/patran-session/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter commands by group and inspect literal references.

Allow filtering and source selection. Display literal text with escaping and preserve the original download when decoding is incomplete.

Implement `fea::fmt_patran_session::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact encoding, comments, line endings and unknown records. Avoid serialization through normalized metadata. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A computed filename remains an expression.
- **Boundary case:** Check non-ASCII labels, clipped final records and an active-looking value. No command, expression or URI may execute.
- **Integration:** add `tests/integration/formats/fea/test_fmt_patran_session.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
