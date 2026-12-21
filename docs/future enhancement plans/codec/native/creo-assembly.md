# Creo Parametric assembly

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/creo-assembly` · **Names to test:** `.asm`, `.asm.N`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_creo_assembly.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require Creo recognition or a confirmed revisioned assembly reference; distinguish Solid Edge.
2. **Disambiguate.** Include competing fixtures from [Solid Edge assembly](../native/edge-assembly.md). Keep ties ambiguous.
3. **Write the positive test first.** Two placements of .prt.3 retain revision 3 even if .prt.4 exists.

### Reuse and related fixtures

- [SOLIDWORKS assembly](../native/solidworks-assembly.md): Reuse occurrence-path, suppression and transform contracts across native product structures.
- [Creo Parametric part](../native/creo-part.md): Share the revision-aware name parser and release matrix; never auto-select the newest saved member.

## Local document provider

Implement `native::fmt_creo_assembly::inspect` against the pinned snapshot. Walk component paths, placements, simplified representations and suppressed states. Resolve revision-specific child paths without choosing the newest automatically.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `revision`, `representations`, `component_paths`, `suppression`, `placements` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/creo-assembly/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle saved representations and highlight a nested component.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_creo_assembly::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** An unversioned reference with two plausible revisions is unresolved.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_creo_assembly.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
