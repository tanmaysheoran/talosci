# Ansys CFX-Solver input definition

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/cfx-definition` · **Names to test:** `.def`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_cfx_definition.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Reject text module-definition files (LIBRARY, EXPORTS) and other text .def; accept binary content matching pinned CFX signatures from release-labelled fixtures (magic unverified). Confirm the uncertain details with release documentation and two independent exports before enabling those capabilities.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed tutorial .def with one fluid domain: assert domain_names has 1 entry and boundary_names includes the tutorial inlet.

## Local document provider

Implement `ansys::fmt_cfx_definition::inspect` against the pinned snapshot. Optional disabled-by-default licensed tool: cfx5cmds CCL export after verifying support and flags for this release in a sandbox with fixed arguments, no network and timeout; parse CCL blocks (FLOW, DOMAIN, BOUNDARY, SOLVER CONTROL) into a tree. Mesh stays opaque statically.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `cfx_release`, `ccl_extracted`, `domain_names`, `boundary_names`, `analysis_type`, `material_names` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/cfx-definition/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a collapsible CCL tree with domain and boundary lists.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_cfx_definition::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Windows DLL .def with EXPORTS: routed to generic text.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_cfx_definition.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
