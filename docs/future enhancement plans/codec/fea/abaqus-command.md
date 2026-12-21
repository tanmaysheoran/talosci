# Abaqus job command file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/abaqus-command` · **Names to test:** `.com`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_abaqus_command.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Treat .com as unrelated executable content unless validated text contains Abaqus job directives and project evidence.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A command manifest mentioning frame.inp exposes that dependency.

### Reuse and related fixtures

- [Abaqus input deck](../fea/abaqus-input.md): Share scoped entity labels and job references. Keyword commonality alone cannot identify a writer.

## Static document records

Implement `fea::fmt_abaqus_command::inspect` against the pinned snapshot. Read only known literal job labels and input filenames; redact environment assignments and keep dynamic command lines opaque.

Bound token and string lengths, decode with a verified encoding and retain source spans. Treat formulas and file-like values as data. Report unsupported grammar separately from malformed content.

Return `job_names`, `input_refs`, `declared_solver` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/abaqus-command/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a declared job to inspect its input reference.

Allow filtering and source selection. Display literal text with escaping and preserve the original download when decoding is incomplete.

Implement `fea::fmt_abaqus_command::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact encoding, comments, line endings and unknown records. Avoid serialization through normalized metadata. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Binary DOS content never enters the text reader.
- **Boundary case:** Check non-ASCII labels, clipped final records and an active-looking value. No command, expression or URI may execute.
- **Integration:** add `tests/integration/formats/fea/test_fmt_abaqus_command.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
