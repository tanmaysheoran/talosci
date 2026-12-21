# Adams solver command file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `fea/adams-control` · **Names to test:** `.acf`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/fea/fmt_adams_control.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require an Adams command sequence and job context.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two requested simulations appear separately.

### Reuse and related fixtures

- [Adams solver model](../fea/adams-model.md): Retain part and marker IDs and source coordinate frames for the corresponding model.

## Static document records

Implement `fea::fmt_adams_control::inspect` against the pinned snapshot. Read model path, simulation requests and print settings as inert declarations. Preserve source order.

Bound token and string lengths, decode with a verified encoding and retain source spans. Treat formulas and file-like values as data. Report unsupported grammar separately from malformed content.

Return `model_refs`, `requests`, `durations` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/fea/adams-control/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a request to inspect its scheduled interval.

Allow filtering and source selection. Display literal text with escaping and preserve the original download when decoding is incomplete.

Implement `fea::fmt_adams_control::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact encoding, comments, line endings and unknown records. Avoid serialization through normalized metadata. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Script branches remain unevaluated.
- **Boundary case:** Check non-ASCII labels, clipped final records and an active-looking value. No command, expression or URI may execute.
- **Integration:** add `tests/integration/formats/fea/test_fmt_adams_control.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
