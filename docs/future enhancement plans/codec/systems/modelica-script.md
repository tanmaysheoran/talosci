# Modelica script

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `systems/modelica-script` · **Names to test:** `.mos`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/systems/fmt_modelica_script.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require Modelica scripting commands and model context.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** One simulation directive and two plot names produce one run request and two channels.

### Reuse and related fixtures

- [Modelica source](../systems/modelica.md): Resolve only literal references to model names.

## Static document records

Implement `systems::fmt_modelica_script::inspect` against the pinned snapshot. Build an ordered list of literal load, translate, simulate and plot calls with input names. Never start a compiler or evaluate arguments.

Bound token and string lengths, decode with a verified encoding and retain source spans. Treat formulas and file-like values as data. Report unsupported grammar separately from malformed content.

Return `commands`, `model_refs`, `requested_outputs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/systems/modelica-script/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter recorded intentions by model and inspect declared output channels.

Allow filtering and source selection. Display literal text with escaping and preserve the original download when decoding is incomplete.

Implement `systems::fmt_modelica_script::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact encoding, comments, line endings and unknown records. Avoid serialization through normalized metadata. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An external command remains unexecuted.
- **Boundary case:** Check non-ASCII labels, clipped final records and an active-looking value. No command, expression or URI may execute.
- **Integration:** add `tests/integration/formats/systems/test_fmt_modelica_script.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
