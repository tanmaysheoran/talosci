# Solid Edge assembly

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/edge-assembly` · **Names to test:** `.asm`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_edge_assembly.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require Solid Edge assembly document evidence before claiming .asm.
2. **Disambiguate.** Include competing fixtures from [Creo Parametric assembly](../native/creo-assembly.md). Keep ties ambiguous.
3. **Write the positive test first.** A two-alternate assembly changes the visible component set.

### Reuse and related fixtures

- [SOLIDWORKS assembly](../native/solidworks-assembly.md): Reuse occurrence-path, suppression and transform contracts across native product structures.
- [Solid Edge part](../native/edge-part.md): Share document role lookup and the Solid Edge provider boundary.

## Local document provider

Implement `native::fmt_edge_assembly::inspect` against the pinned snapshot. Index occurrence transforms, linked .par and .psm documents, alternate assemblies and suppressed nodes from an approved provider.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `occurrences`, `alternates`, `part_refs`, `transforms` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/edge-assembly/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Choose an alternate and isolate occurrences by path.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_edge_assembly::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A Creo .asm.1 cannot be silently selected as a Solid Edge child.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_edge_assembly.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
