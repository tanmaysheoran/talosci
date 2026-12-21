# Solid Edge weldment

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/edge-weldment` · **Names to test:** `.pwd`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_edge_weldment.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Treat .pwd as a candidate for legacy weldments only with verified Solid Edge provenance.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A two-component weldment maps one seam to both components.

### Reuse and related fixtures

- [Solid Edge part](../native/edge-part.md): Share document role lookup and the Solid Edge provider boundary.

## Local document provider

Implement `native::fmt_edge_weldment::inspect` against the pinned snapshot. Use a matching historical reader or approved export to map weld features to component occurrences. Record unavailable feature metadata explicitly.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `release`, `components`, `weld_features`, `materials` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/edge-weldment/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select weld groups and highlight connected bodies.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_edge_weldment::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Unrelated .pwd bytes remain unrecognized.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_edge_weldment.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
