# Simcenter finite element model

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `native/nx-fem` · **Names to test:** `.fem`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/native/fmt_nx_fem.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Separate a Simcenter FEM document from an ASCII bulk-data deck by reader-confirmed class.
2. **Disambiguate.** Include competing fixtures from [Nastran bulk data](../fea/nastran-bulk.md), [OptiStruct input deck](../fea/optistruct.md). Keep ties ambiguous.
3. **Write the positive test first.** A two-collector bracket isolates shell elements from solids.

## Local document provider

Implement `native::fmt_nx_fem::inspect` against the pinned snapshot. Read mesh collectors, node and element labels, property assignments and idealized part references from a Simcenter export or validated neutral mesh.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `collectors`, `node_count`, `element_types`, `part_refs` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/native/nx-fem/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Toggle collectors and pick elements by original label.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `native::fmt_nx_fem::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A Nastran BEGIN BULK file is routed to deck candidates.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/native/test_fmt_nx_fem.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
