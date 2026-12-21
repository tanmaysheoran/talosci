# OpticStudio binary lens

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `adjacent/zemax-binary` · **Names to test:** `.zos`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/adjacent/fmt_zemax_binary.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm OpticStudio file type and supported release with an approved reader.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A two-element sequential reference retains surface order.

### Reuse and related fixtures

- [OpticStudio text lens](../adjacent/zemax-text.md): Use a shared lens catalog for supported sequential exports.

## Local document provider

Implement `adjacent::fmt_zemax_binary::inspect` against the pinned snapshot. Read saved lens or object data through an authorized passive export. Preserve sequential versus nonsequential mode and coating references. Avoid running analysis or user DLLs.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `mode`, `release`, `surfaces`, `objects`, `coatings` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/adjacent/zemax-binary/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a surface or object and inspect saved optical properties.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `adjacent::fmt_zemax_binary::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unsupported user-defined surface remains a labeled gap.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/adjacent/test_fmt_zemax_binary.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
