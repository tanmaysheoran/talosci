# Ansys Fluent boundary profile file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/fluent-profile` · **Names to test:** `.prof`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_fluent_profile.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require leading ((name type count) with type point, line, radial, axial or transient, followed by (field value ...) lists; reject CSV and gprof output.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Hand-authored point profile with 5 points and x, y, z, x-velocity: assert point_count=5 and field_names includes x-velocity.

### Reuse and related fixtures

- [Ansys Fluent legacy case file (text or binary sections)](../ansys/fluent-case.md): Link case roles only after verifying the source context and zone identifiers.

## Time series and tables

Implement `ansys::fmt_fluent_profile::inspect` against the pinned snapshot. Parse nested lists statically into named columns, validating each column length against the declared count; capture coordinate columns (x, y, z or r) and data fields. Cap counts and token lengths. CSV-style profiles route to generic CSV.

Index sections, columns and source records before sampling. Preserve original units, duplicate abscissae and independent runs. Use a validity mask for missing, invalid or overflowed entries.

Return `profile_names`, `profile_type`, `point_count`, `field_names`, `coordinate_fields`, `value_ranges` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/fluent-profile/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Scatter points colored by a chosen field; line and radial types plot field versus coordinate.

Provide a source-row cursor and synchronized table. Downsample within each series while retaining endpoints, local extrema and gaps. Keep the table available for nonnumeric data.

Implement `ansys::fmt_fluent_profile::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep original numeric spellings, delimiters, record ordering and precision. Derived arrays and plots are cache entries. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Declared count 5 with 4 values in one column: reject with column_length_mismatch.
- **Boundary case:** Add a repeated key and a missing numeric value. Verify distinct rows, no artificial zero, and stable source selection after filtering.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_fluent_profile.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
