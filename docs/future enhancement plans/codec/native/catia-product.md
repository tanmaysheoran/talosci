# CATIA product

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/catia-product` · **Names to test:** `.CATProduct`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_catia_product.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Confirm product-document type and occurrence hierarchy.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Two wheels sharing a part number keep distinct instance names.

### Reuse and related fixtures

- [SOLIDWORKS assembly](../native/solidworks-assembly.md): Reuse occurrence-path, suppression and transform contracts across native product structures.

## Local document provider

Implement `native::fmt_catia_product::inspect` against the pinned snapshot. Resolve references to CATPart or nested CATProduct, preserving instance versus reference names and component placements. Match CGR only to a proven representation.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `part_numbers`, `instance_paths`, `placements`, `representations` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/catia-product/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Expand the product tree and ghost all except a selected instance.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_catia_product::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unavailable external part remains in the tree.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_catia_product.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
