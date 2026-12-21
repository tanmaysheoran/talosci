# SOLIDWORKS material database

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/solidworks-material` · **Names to test:** `.sldmat`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_solidworks_material.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Verify the materials XML vocabulary including classification and material elements.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two grades with equal density remain separately selectable by class and name.

## Static document records

Implement `native::fmt_solidworks_material::inspect` against the pinned snapshot. Traverse material classes and physical property records. Retain raw unit codes, temperature dependence and property names. Treat equations as text.

Bound token and string lengths, decode with a verified encoding and retain source spans. Treat formulas and file-like values as data. Report unsupported grammar separately from malformed content.

Return `classes`, `materials`, `density`, `elastic_modulus`, `temperature_tables` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/solidworks-material/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter material classes and plot a selected temperature-dependent property with explicit units.

Allow filtering and source selection. Display literal text with escaping and preserve the original download when decoding is incomplete.

Implement `native::fmt_solidworks_material::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact encoding, comments, line endings and unknown records. Avoid serialization through normalized metadata. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A nonnumeric modulus is unknown, never silently parsed as zero.
- **Boundary case:** Check non-ASCII labels, clipped final records and an active-looking value. No command, expression or URI may execute.
- **Integration:** add `tests/integration/formats/native/test_fmt_solidworks_material.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
