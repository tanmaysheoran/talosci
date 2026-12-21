# Ansys CFX multi-configuration definition

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/cfx-multiconfig-definition` · **Names to test:** `.mdef`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_cfx_multiconfig_definition.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match .mdef with pinned CFX signatures (verify on a licensed multi-configuration run); expect embedded configuration sub-definitions and possibly referenced per-configuration .def files beside it. Reject text .mdef lacking those signatures.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed two-configuration run: assert configuration_count=2 after extraction and configuration_names preserve run order.

### Reuse and related fixtures

- [Ansys CFX-Solver input definition](../ansys/cfx-definition.md): Reuse passive CCL tree extraction only for file roles supported by the provider.

## Local document provider

Implement `ansys::fmt_cfx_multiconfig_definition::inspect` against the pinned snapshot. With the licensed cfx5cmds option enabled, extract CCL and list configuration names, order and inter-configuration initialisation links after proving the tool accepts .mdef. Statically record magic and sibling .def references only. Per-configuration meshes stay opaque.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `cfx_release`, `configuration_names`, `configuration_count`, `ccl_extracted`, `referenced_definitions` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/cfx-multiconfig-definition/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a configuration sequence timeline; each step opens its CCL tree or linked cfx-definition preview.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_cfx_multiconfig_definition::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** mdef with tools disabled: metadata limited to magic and siblings, no error, preview shows a tools-disabled note.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_cfx_multiconfig_definition.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
