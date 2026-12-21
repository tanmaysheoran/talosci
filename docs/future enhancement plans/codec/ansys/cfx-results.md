# Ansys CFX results file

[Family guide](README.md) · [Shared build order](../README.md) · [Inspection contract](../inspection.md) · [Acceptance suite](../verification.md)

**Proposed inspection ID:** `ansys/cfx-results` · **Names to test:** `.res`

## Recognition and first test

Start with C1–C2. Add `crates/talos-core/src/formats/ansys/fmt_cfx_results.rs` and register its descriptor in the family `mod.rs`. Keep the identifier separate from persisted artifact kinds.

1. **Probe.** Require pinned CFX binary signatures; reject Polyflow .res by its own pinned signature. Link run-directory NAME_001.out and NAME_001/ transient NNN.trn files.
2. **Disambiguate.** Include competing fixtures from [Ansys Polyflow results file](../ansys/polyflow-results.md), [Abaqus restart data](../fea/abaqus-restart.md), [Adams result channels](../fea/adams-results.md). Keep ties ambiguous.
3. **Write the positive test first.** Licensed tutorial result: assert domain_names and node_count equal values printed in the sibling .out.

### Reuse and related fixtures

- [Ansys CFX-Solver input definition](../ansys/cfx-definition.md): Reuse passive CCL tree extraction only for file roles supported by the provider.

## Indexed result reader

Implement `ansys::fmt_cfx_results::inspect` against the pinned snapshot. Optional disabled-by-default tools: cfx5cmds CCL extraction, cfx5mondata monitor CSV, cfx5export to CGNS or EnSight (verify flags with -help), or licensed DPF CFX reader for mesh and variables. Run sandboxed; ingest outputs as source-bound preview inputs. Nothing decoded statically.

Build a directory of result blocks, dimensions, associations and offsets before reading values. Load one requested block at a time. Qualify identifiers by run and owning entity. Keep unverified companion relationships separate.

Return `cfx_release`, `domain_names`, `node_count`, `variable_names`, `timestep_count`, `ccl_extracted`, `companion_output` under `metadata`. Capture expected values, types, units and unknown reasons in `crates/talos-core/tests/fixtures/formats/ansys/cfx-results/expected.json`. Keep original IDs alongside display labels.

## Interactive preview

**Primary interaction:** Map a chosen variable to a surface contour from the derived export; chart monitors from CSV.

Offer selectors only for combinations present in the catalog. Show source values in a table when spatial correlation fails. Preserve missing samples and component labels.

Implement `ansys::fmt_cfx_results::preview` using C3 selectors and C4 payloads. Check the same selection with `talos inspect PATH --rev REV --view ID --json` and in Workbench. Expose the reader version and limitations on partial results.

## Storage and release criteria

Use `raw-cdc`. Keep the original result records and precision. Store only bounded selection artifacts in the disposable cache. Apply the [compatibility rules](../storage.md) before changing any persisted layout.

- **Adverse case:** Tools disabled: metadata limited to signature and companions, preview card only.
- **Boundary case:** Request one selection, switch to another and verify the first response cannot overwrite the second. Repeat with an incomplete last block.
- **Integration:** add `tests/integration/formats/ansys/test_fmt_cfx_results.py` and a Workbench test of the primary action. Verify the positive oracle at an old revision, then restore both revisions byte-for-byte without the preview cache. Run the linked acceptance suite and update the architecture registry.
