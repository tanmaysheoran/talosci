# Parasolid binary transmit

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `cad/parasolid-binary` · **Names to test:** `.x_b`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/cad/fmt_parasolid_binary.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require a supported binary transmit reader to identify the stream and release.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Binary and text exports of a cylinder agree on axis length within export tolerance.

### Reuse and related fixtures

- [Parasolid text transmit](../cad/parasolid-text.md): Reuse the kernel capability matrix and post-import entity mapping. Keep transport validation separate.

## Local document provider

Implement `cad::fmt_parasolid_binary::inspect` against the pinned snapshot. Ask the licensed kernel or translator for partitions and body class. Map per-body meshes and facet IDs; preserve mixed B-rep and facet classifications and declared model scale.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `transmit_version`, `body_classes`, `facet_count`, `bounds` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/cad/parasolid-binary/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Select a body class and highlight its sampled facets with their source IDs.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `cad::fmt_parasolid_binary::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** A clipped stream must report incomplete import, never an empty valid part.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/cad/test_fmt_parasolid_binary.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
