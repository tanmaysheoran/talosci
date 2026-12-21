# SOLIDWORKS assembly

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/solidworks-assembly` · **Names to test:** `.sldasm`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_solidworks_assembly.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Keep cad.solidworks. Confirm assembly role from the document interface; validate referenced configurations independently.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Insert the same bolt twice 25 mm apart plus a suppressed washer. Expect two visible placements, one bolt definition and one suppressed node. Change only the bolt file and verify cache invalidation.

### Reuse and related fixtures

- [SOLIDWORKS part](../native/solidworks-part.md): Share the Document Manager capability check and configuration keys. Test the requested document type independently.

## Local document provider

Implement `native::fmt_solidworks_assembly::inspect` against the pinned snapshot. Enumerate root configurations, component occurrence paths, transforms, referenced documents, virtual parts, suppression and lightweight flags via Document Manager where available. Resolve literal snapshot paths before a translator sees any input. Compose transforms from parent to child once; store definition and occurrence IDs separately.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `configurations`, `definitions`, `occurrences`, `suppressed`, `virtual_parts`, `unresolved`, `transforms` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/solidworks-assembly/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Expand the selected configuration tree and hide one occurrence while keeping its siblings visible. Highlight unresolved nodes and expose the referenced configuration beside each part.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_solidworks_assembly::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Two same-named bolts in different directories with an unresolved saved path must not silently bind. A cyclic subassembly stops at the repeated ancestor.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_solidworks_assembly.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
