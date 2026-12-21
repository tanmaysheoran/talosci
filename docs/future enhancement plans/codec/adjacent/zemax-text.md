# OpticStudio text lens

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `adjacent/zemax-text` · **Names to test:** `.zmx`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/adjacent/fmt_zemax_text.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Validate lens version and sequential surface keywords; detect supported text encoding.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two planar surfaces separated by 5 mm display a 5 mm axial difference.

## Static record parser

Implement `adjacent::fmt_zemax_text::inspect` against the pinned snapshot. Read UNIT, SURF, CURV, DISZ, GLAS, wavelength and aperture records. Accumulate known axial locations; keep solves and pickups symbolic.

Tokenize first, keeping source byte ranges and original identifiers. Resolve forward references in a second pass. Bound continuations, nesting, expansions and includes. Preserve unsupported statements as inert records.

Return `units`, `surfaces`, `glasses`, `wavelengths`, `apertures` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/adjacent/zemax-text/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a surface on a sequential layout and inspect curvature and material.

Link each selected item back to its source span. Offer a filterable record outline for unresolved constructs; make no assumptions about runtime state.

Implement `adjacent::fmt_zemax_text::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Preserve comments, formatting, ordering, implicit defaults and unsupported commands. Never round-trip via the parsed syntax tree. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A coordinate break without a supported transform ends the inferred axis.
- **Boundary case:** Repeat with CRLF, a missing terminal newline and a deliberately unsupported directive. Check stable ordering and that no directive is executed.
- **Integration:** add `tests/integration/formats/adjacent/test_fmt_zemax_text.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
