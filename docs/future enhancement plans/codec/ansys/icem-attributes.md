# Ansys ICEM CFD attribute file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/icem-attributes` · **Names to test:** `.atr`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_icem_attributes.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Expect a text attribute or solver-parameter file paired with .uns (grammar unverified); pin with two licensed saves targeting different solvers and require an ICEM sibling before claiming. Reject binary content.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed save targeting Fluent: assert solver_target is recorded and parameter_names is non-empty.

### Reuse and related fixtures

- [Ansys ICEM CFD tetin geometry](../ansys/icem-tetin-geometry.md): Keep the source family names for matching verified geometry and solver regions.

## Static document records

Implement `ansys::fmt_icem_attributes::inspect` against the pinned snapshot. After pinning, parse key-value records into solver target and parameter names; store unknown lines verbatim with line numbers. Never evaluate or forward values to a solver. Retain undocumented parameters as literal values without inferring units.

Bound token and string lengths, decode with a verified encoding and retain source spans. Treat formulas and file-like values as data. Report unsupported grammar separately from malformed content.

Return `solver_target`, `parameter_names`, `linked_files`, `line_count` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/icem-attributes/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Filter the attribute table by solver and select a family to inspect its literal parameter declarations.

Allow filtering and source selection. Display literal text with escaping and preserve the original download when decoding is incomplete.

Implement `ansys::fmt_icem_attributes::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Retain exact encoding, comments, line endings and unknown records. Avoid serialization through normalized metadata. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** .atr text without ICEM siblings: left unclaimed as generic text.
- **Boundary case:** Check non-ASCII labels, clipped final records and an active-looking value. No command, expression or URI may execute.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_icem_attributes.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
