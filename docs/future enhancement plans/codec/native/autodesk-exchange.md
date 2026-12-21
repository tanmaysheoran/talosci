# Autodesk building component exchange

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/autodesk-exchange` · **Names to test:** `.adsk`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_autodesk_exchange.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm an Autodesk exchange package via its originating export; treat unknown variants as unverified. Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** A pump export shows inlet and outlet as separate connectors.

### Reuse and related fixtures

- [Autodesk Inventor part](../native/inventor-part.md): Share unit normalization and the supported Inventor document interface.

## Local document provider

Implement `native::fmt_autodesk_exchange::inspect` against the pinned snapshot. Read published connector points, classification and orientation from a linked BIM component export. Require unit evidence before drawing connector offsets.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `category`, `connectors`, `orientation`, `units` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/autodesk-exchange/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Pick an approved connector to inspect its orientation.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_autodesk_exchange::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An undocumented payload remains candidate-only.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_autodesk_exchange.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
