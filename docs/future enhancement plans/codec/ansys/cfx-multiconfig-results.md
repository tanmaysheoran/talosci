# Ansys CFX multi-configuration results

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/cfx-multiconfig-results` · **Names to test:** `.mres`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_cfx_multiconfig_results.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Match .mres with pinned CFX signatures (verify on a licensed multi-configuration run); link per-configuration .res files written alongside and the run's .out log. Reject when no CFX signature matches.
2. **Disambiguate.** Test a valid suffix on unrelated bytes and a longer lookalike name. Neither alone establishes this format.
3. **Write the positive test first.** Licensed two-configuration run: assert configuration_result_paths has 2 entries matching the .out configuration list.

### Reuse and related fixtures

- [Ansys CFX results file](../ansys/cfx-results.md): Share run identity, time and monitor naming rules.

## Indexed result reader

Implement `ansys::fmt_cfx_multiconfig_results::inspect` against the pinned snapshot. List configuration results through cfx5cmds or DPF only when enabled and proven to accept .mres; otherwise link sibling configuration .res by the naming pattern observed on the fixture and read configuration names from the paired .out. Combined fields stay opaque.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `cfx_release`, `configuration_names`, `configuration_result_paths`, `timestep_count` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/cfx-multiconfig-results/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Show a configuration selector whose entries open linked cfx-results previews and residual charts.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `ansys::fmt_cfx_multiconfig_results::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Mres whose configuration .res siblings are missing: list empty, missing_configuration warning, card preview only.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_cfx_multiconfig_results.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
