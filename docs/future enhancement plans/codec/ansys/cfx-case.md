# Ansys CFX-Pre case file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/cfx-case` · **Names to test:** `.cfx`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_cfx_case.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match .cfx; content is expected to be proprietary binary (pin magic by diffing leading bytes of two different release-labelled saves). Exclude ICEM .cfx5 exports and CFX-Pre session scripts (.pre).
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed CFX-Pre save of a tutorial case: assert header_signature is pinned and companion_definitions lists the written .def.

### Reuse and related fixtures

- [Ansys CFX-Solver input definition](../ansys/cfx-definition.md): Reuse passive CCL tree extraction only for file roles supported by the provider.

## Local document provider

Implement `ansys::fmt_cfx_case::inspect` against the pinned snapshot. Record magic and companion .def or .res with an explicit project association. Optional disabled-by-default licensed cfx5cmds CCL extraction only if proven to accept .cfx (unverified); never launch CFX-Pre sessions. Mesh and physics stay opaque otherwise.

Start with a capability probe for the exact saved release and document class. Keep property access, stored representations and live geometry as separate capabilities. Prefer the documented passive reader; accept a neutral export only with source and configuration identity.

Return `header_signature`, `byte_size`, `cfx_release`, `ccl_extracted`, `companion_definitions` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/cfx-case/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a card; render a CCL tree when extraction succeeded.

Use a selectable record tree or property table when geometry is unavailable. Label embedded imagery with its saved state. Omit controls the provider does not permit.

Implement `ansys::fmt_cfx_case::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep proprietary streams intact. Changes to SDK or document versions invalidate derived reports only. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Unrelated text .cfx: magic mismatch, unclaimed.
- **Boundary case:** Repeat with the provider absent, license declined and a newer file. No installation, conversion prompt, write-back or repository change may occur.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_cfx_case.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
